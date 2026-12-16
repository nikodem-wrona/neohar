//! `nh mcp --task <taskId>`: the MCP server (stdio, JSON-RPC lines) that each harness gets
//! (protocol section 9). It forwards each tool call to the local listener of its node, with the
//! token of the task from `NEOHAR_TASK_TOKEN`.

use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

use crate::local::{ToolCall, ToolResult};

/// The MCP version that the server speaks when the client names none.
const PROTOCOL_VERSION: &str = "2025-06-18";

/// The descriptions and input schemas of the node tools.
pub fn tools() -> Value {
    json!([
        {
            "name": "report_progress",
            "description": "Tell the person what you do now, in one short line (at most 200 characters). Call it when you start a new step.",
            "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}
        },
        {
            "name": "ask_question",
            "description": "Ask the person a question when you cannot go on without an answer. Give options when there are few good answers. After this call, end your turn: the answer comes as your next prompt.",
            "inputSchema": {"type": "object", "properties": {
                "text": {"type": "string"},
                "options": {"type": "array", "items": {"type": "string"}}
            }, "required": ["text"]}
        },
        {
            "name": "find_nodes",
            "description": "List the machines (nodes) of the swarm: their description, skills, harnesses, and whether they are online and busy. Give tags to keep only the nodes with a skill that has one of them.",
            "inputSchema": {"type": "object", "properties": {
                "tags": {"type": "array", "items": {"type": "string"}}
            }}
        },
        {
            "name": "get_node_card",
            "description": "Read the full card of one node: its skills, projects, tools with versions, hardware (OS, CPU, memory, GPU) and permission profiles.",
            "inputSchema": {"type": "object", "properties": {"node": {"type": "string"}}, "required": ["node"]}
        },
        {
            "name": "delegate_task",
            "description": "Give a sub-task to an agent on another node (or this one). Use find_nodes and get_node_card first to choose the node and a project id from its card. After this call, end your turn: the result of the sub-task comes as your next prompt.",
            "inputSchema": {"type": "object", "properties": {
                "node": {"type": "string"},
                "prompt": {"type": "string"},
                "project": {"type": "string"},
                "harness": {"type": "string", "enum": ["claude", "codex", "any"]},
                "profile": {"type": "string", "enum": ["read-only", "edit-in-folder", "full"]}
            }, "required": ["node", "prompt", "project"]}
        },
        {
            "name": "ask_node",
            "description": "Ask an agent on another node a question about that machine or its projects. It can read but not change anything. After this call, end your turn: the answer comes as your next prompt.",
            "inputSchema": {"type": "object", "properties": {
                "node": {"type": "string"},
                "question": {"type": "string"}
            }, "required": ["node", "question"]}
        },
        {
            "name": "approve",
            "description": "The permission prompt of the node: Claude Code calls it when a tool needs a permission. Do not call it yourself.",
            "inputSchema": {"type": "object", "properties": {
                "tool_name": {"type": "string"},
                "input": {"type": "object"},
                "tool_use_id": {"type": "string"}
            }, "required": ["tool_name", "input"]}
        },
        {
            "name": "request_command",
            "description": "Run a shell command that your sandbox blocks (for example, open an app or use the network). The node asks the person or checks its rules, then runs the command in the task folder outside the sandbox and gives you the exit code and the output. If the person has not answered yet, end your turn: the answer comes as your next prompt.",
            "inputSchema": {"type": "object", "properties": {
                "command": {"type": "string"},
                "reason": {"type": "string", "description": "Why the task needs it, in one short line."}
            }, "required": ["command"]}
        },
        {
            "name": "send_message",
            "description": "Send a short message to another running task, given as <node>/<taskId>. The other agent reads it when its next turn starts.",
            "inputSchema": {"type": "object", "properties": {
                "task": {"type": "string"},
                "text": {"type": "string"}
            }, "required": ["task", "text"]}
        }
    ])
}

/// Where the tool calls go.
#[derive(Clone, Debug)]
pub struct Link {
    pub url: String,
    pub token: String,
    pub task_id: String,
    /// The tools that this agent gets (`NEOHAR_TOOLS`); `None` gives all of them.
    pub tools: Option<Vec<String>>,
}

impl Link {
    /// The tools of [`tools`] that this agent gets.
    fn tools(&self) -> Value {
        let all = tools();
        let Some(names) = &self.tools else {
            return all;
        };
        Value::Array(
            all.as_array()
                .into_iter()
                .flatten()
                .filter(|tool| {
                    tool.get("name")
                        .and_then(Value::as_str)
                        .is_some_and(|name| names.iter().any(|n| n == name))
                })
                .cloned()
                .collect(),
        )
    }
}

impl Link {
    async fn call(&self, http: &reqwest::Client, tool: &str, arguments: Value) -> ToolResult {
        let response = http
            .post(format!("{}/local/{}", self.url, self.task_id))
            .bearer_auth(&self.token)
            .json(&ToolCall {
                tool: tool.to_owned(),
                arguments,
            })
            .send()
            .await;
        match response {
            Ok(response) if response.status().is_success() => {
                response.json().await.unwrap_or_else(|error| ToolResult {
                    text: format!("The node gave a bad answer: {error}"),
                    is_error: true,
                })
            }
            Ok(response) => ToolResult {
                text: format!("The node answered {}.", response.status()),
                is_error: true,
            },
            Err(error) => ToolResult {
                text: format!("The node does not answer: {error}"),
                is_error: true,
            },
        }
    }
}

/// Serves MCP on `input` and `output` until `input` ends.
pub async fn serve(
    link: Link,
    input: impl AsyncBufRead + Unpin,
    mut output: impl AsyncWrite + Unpin,
) -> std::io::Result<()> {
    let http = reqwest::Client::new();
    let mut lines = input.lines();
    while let Some(line) = lines.next_line().await? {
        let Ok(request) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = request.get("id").cloned() else {
            // A notification, for example `notifications/initialized`.
            continue;
        };
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        let reply = match method {
            "initialize" => json!({"jsonrpc": "2.0", "id": id, "result": {
                "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL_VERSION),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "neohar", "version": env!("CARGO_PKG_VERSION")},
            }}),
            "ping" => json!({"jsonrpc": "2.0", "id": id, "result": {}}),
            "tools/list" => json!({"jsonrpc": "2.0", "id": id, "result": {"tools": link.tools()}}),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
                let result = link.call(&http, name, arguments).await;
                json!({"jsonrpc": "2.0", "id": id, "result": {
                    "content": [{"type": "text", "text": result.text}],
                    "isError": result.is_error,
                }})
            }
            _ => {
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("no method {method}")}})
            }
        };
        output.write_all(reply.to_string().as_bytes()).await?;
        output.write_all(b"\n").await?;
        output.flush().await?;
    }
    Ok(())
}
