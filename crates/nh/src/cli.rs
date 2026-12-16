//! The CLI: the first client of the app API (`nh task new`, `nh task ls`, `nh task show`).
//!
//! It reads `cli.toml` in the config folder: `server` (for example `ws://pi:7700/app`),
//! `token` and `app_id`. `NEOHAR_SERVER`, `NEOHAR_TOKEN` and `NEOHAR_APP_ID` replace them.

use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Context as _, bail};
use clap::{Args, Subcommand};
use nh_a2a::app::{CreateTask, Delivery, ListTasks, TaskDetail, topic};
use nh_a2a::types::{Message, TaskState};
use nh_client::Client;
use serde::Deserialize;
use serde_json::Value;

use crate::dirs;

/// How long `--follow` waits between two tries to reach the server.
const RECONNECT_EVERY: Duration = Duration::from_secs(2);

#[derive(Args, Clone, Debug, Default)]
pub struct Connection {
    /// The app API of the server, for example ws://pi:7700/app.
    #[arg(long, global = true)]
    server: Option<String>,
}

#[derive(Args)]
pub struct NodesArgs {
    /// Show the card of this node: its skills, projects, tools, hardware and profiles.
    node: Option<String>,
    /// Print the card as JSON.
    #[arg(long, requires = "node")]
    json: bool,
    #[command(flatten)]
    connection: Connection,
}

#[derive(Subcommand)]
pub enum TaskCommand {
    /// Send a task to a node. Follows it to the end unless --detach is given.
    New(NewTask),
    /// List the tasks, newest first.
    Ls(ListArgs),
    /// Show one task. --follow prints each change until the task ends.
    Show(ShowArgs),
    /// Cancel a task. The node kills the harness.
    Cancel(TaskArg),
    /// Answer the open question of a task. The agent continues with the answer.
    Answer(AnswerArgs),
    /// Run a FAILED task again: resume its session with "continue" or with your text.
    Retry(RetryArgs),
}

#[derive(Args)]
pub struct AnswerArgs {
    #[command(flatten)]
    connection: Connection,
    /// <node>/<taskId>
    task: String,
    /// The answer. A number picks one of the options of the question.
    #[arg(required = true, num_args = 1..)]
    text: Vec<String>,
}

#[derive(Args)]
pub struct RetryArgs {
    #[command(flatten)]
    connection: Connection,
    /// <node>/<taskId>
    task: String,
    /// What to tell the agent; default "continue".
    text: Vec<String>,
}

#[derive(Args)]
pub struct NewTask {
    #[command(flatten)]
    connection: Connection,
    /// The node that runs the task, for example mac-1.
    #[arg(long)]
    node: String,
    /// A project id of the node (a [[projects]] entry of its node.toml); default: the default
    /// project of the node.
    #[arg(long)]
    project: Option<String>,
    /// The harness: claude, codex, gemini, or any (the node picks one that is not at its limit).
    #[arg(long, default_value = "claude")]
    harness: String,
    /// A permission profile; default: the default of the node.
    #[arg(long)]
    profile: Option<String>,
    /// A short title; default: the first line of the prompt.
    #[arg(long)]
    title: Option<String>,
    /// Do not follow the task: print its reference and stop.
    #[arg(long)]
    detach: bool,
    /// The prompt.
    #[arg(required = true, num_args = 1..)]
    prompt: Vec<String>,
}

#[derive(Args)]
pub struct ListArgs {
    #[command(flatten)]
    connection: Connection,
    #[arg(long)]
    node: Option<String>,
    /// SUBMITTED, WORKING, INPUT_REQUIRED, COMPLETED, FAILED, CANCELED or REJECTED.
    #[arg(long)]
    state: Option<String>,
    #[arg(long, default_value_t = 20)]
    limit: u32,
}

#[derive(Args)]
pub struct ShowArgs {
    #[command(flatten)]
    connection: Connection,
    /// <node>/<taskId>
    task: String,
    #[arg(long, short)]
    follow: bool,
}

#[derive(Args)]
pub struct TaskArg {
    #[command(flatten)]
    connection: Connection,
    /// <node>/<taskId>
    task: String,
}

/// `cli.toml`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct CliConfig {
    server: Option<String>,
    token: Option<String>,
    app_id: Option<String>,
}

pub(crate) struct Target {
    pub(crate) url: String,
    token: String,
    app_id: String,
}

pub(crate) fn target(connection: &Connection) -> anyhow::Result<Target> {
    let path = dirs::config().join("cli.toml");
    let config: CliConfig = match std::fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).with_context(|| format!("{}", path.display()))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => CliConfig::default(),
        Err(error) => return Err(error).with_context(|| format!("{}", path.display())),
    };
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let url = connection
        .server
        .clone()
        .or_else(|| env("NEOHAR_SERVER"))
        .or(config.server)
        .unwrap_or_else(|| "ws://pi:7700/app".into());
    let Some(token) = env("NEOHAR_TOKEN").or(config.token) else {
        bail!(
            "no app token: put `token = \"...\"` in {} (an [[apps]] token of server.toml)",
            path.display()
        );
    };
    let app_id = env("NEOHAR_APP_ID")
        .or(config.app_id)
        .unwrap_or_else(|| "cli".into());
    Ok(Target { url, token, app_id })
}

pub(crate) async fn connect(target: &Target) -> anyhow::Result<Client> {
    Ok(Client::connect(&target.url, &target.token, &target.app_id).await?)
}

fn split_ref(task: &str) -> anyhow::Result<(&str, &str)> {
    task.split_once('/')
        .filter(|(node, id)| !node.is_empty() && !id.is_empty())
        .context("give the task as <node>/<taskId>")
}

pub async fn nodes(args: &NodesArgs) -> anyhow::Result<ExitCode> {
    let client = connect(&target(&args.connection)?).await?;
    if let Some(node) = &args.node {
        let card = client.node_card(node).await?;
        if args.json {
            println!("{}", serde_json::to_string_pretty(&card)?);
        } else {
            for line in card_lines(&card) {
                println!("{line}");
            }
        }
        return Ok(ExitCode::SUCCESS);
    }
    let nodes = client.nodes().await?;
    if nodes.is_empty() {
        println!("No nodes. Add [[nodes]] to server.toml.");
    }
    for node in nodes {
        let state = if node.online { "online" } else { "offline" };
        let mut line = format!(
            "{:<10} {:<8} busy {}  {}",
            node.node,
            state,
            node.busy,
            node.harnesses.join(", ")
        );
        if node.queued > 0 {
            line.push_str(&format!("  ({} queued)", node.queued));
        }
        if !node.description.is_empty() {
            line.push_str(&format!("  - {}", node.description));
        }
        println!("{line}");
    }
    Ok(ExitCode::SUCCESS)
}

pub async fn task(command: TaskCommand) -> anyhow::Result<ExitCode> {
    match command {
        TaskCommand::New(new) => {
            let target = target(&new.connection)?;
            let client = connect(&target).await?;
            let created = client
                .create(&CreateTask {
                    node: new.node.clone(),
                    prompt: new.prompt.join(" "),
                    project: new.project.clone(),
                    harness: new.harness.clone(),
                    profile: new.profile.clone(),
                    title: new.title.clone(),
                    request_id: Some(nh_a2a::new_id()),
                })
                .await?;
            let reference = format!("{}/{}", created.node, created.task_id);
            if new.detach {
                match created.delivery {
                    Delivery::Delivered => println!("{reference}"),
                    Delivery::Queued => println!(
                        "{reference} (queued: {} does not answer; the server sends the task when it is back)",
                        created.node
                    ),
                    Delivery::Failed | Delivery::AlreadyAnswered => {
                        println!("{reference} (the node refused the task)")
                    }
                }
                return Ok(ExitCode::SUCCESS);
            }
            let printer = Printer {
                from_start: true,
                ..Printer::default()
            };
            follow(
                &target,
                Some(client),
                printer,
                &created.node,
                &created.task_id,
            )
            .await
        }
        TaskCommand::Ls(list) => {
            let client = connect(&target(&list.connection)?).await?;
            let state = match &list.state {
                Some(text) => {
                    Some(TaskState::parse(text).with_context(|| format!("no state {text:?}"))?)
                }
                None => None,
            };
            let page = client
                .tasks(&ListTasks {
                    node: list.node.clone(),
                    state,
                    cursor: None,
                    limit: Some(list.limit),
                })
                .await?;
            if page.tasks.is_empty() {
                println!("No tasks.");
            }
            for row in page.tasks {
                let state = if row.queued {
                    "QUEUED".to_owned()
                } else {
                    row.state.short().to_owned()
                };
                println!(
                    "{:<10} {}  {:<14} {:<16} {}",
                    time(&row.updated_at),
                    format_args!("{}/{}", row.node, row.task_id),
                    state,
                    row.project.as_deref().unwrap_or("-"),
                    row.title
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        TaskCommand::Show(show) => {
            let target = target(&show.connection)?;
            let (node, id) = split_ref(&show.task)?;
            if show.follow {
                return follow(&target, None, Printer::default(), node, id).await;
            }
            let client = connect(&target).await?;
            let detail = client.task(node, id).await?;
            let mut printer = Printer::default();
            printer.print(&detail);
            Ok(exit_code(detail.row.state))
        }
        TaskCommand::Answer(args) => {
            let client = connect(&target(&args.connection)?).await?;
            let (node, id) = split_ref(&args.task)?;
            let detail = client.task(node, id).await?;
            let Some(question) = detail.question else {
                bail!(
                    "the task has no open question (it is {})",
                    detail.row.state.short()
                );
            };
            let mut text = args.text.join(" ");
            // "2" picks the second option.
            if let (Ok(number), Some(options)) = (text.trim().parse::<usize>(), &question.options)
                && let Some(option) = number.checked_sub(1).and_then(|i| options.get(i))
            {
                text = option.clone();
            }
            let delivered = client
                .answer(&nh_a2a::app::AnswerTask {
                    node: node.to_owned(),
                    task_id: id.to_owned(),
                    question_id: question.question_id,
                    text: text.clone(),
                    request_id: Some(nh_a2a::new_id()),
                })
                .await?;
            match delivered.delivery {
                Delivery::Delivered => println!("Answered: {text}"),
                Delivery::Queued => {
                    println!("Queued: {node} does not answer now; the server sends it later.")
                }
                Delivery::AlreadyAnswered => println!("The question has an answer already."),
                Delivery::Failed => println!("The node refused the answer."),
            }
            Ok(ExitCode::SUCCESS)
        }
        TaskCommand::Retry(args) => {
            let client = connect(&target(&args.connection)?).await?;
            let (node, id) = split_ref(&args.task)?;
            let text = args.text.join(" ");
            let delivered = client
                .retry(&nh_a2a::app::RetryTask {
                    node: node.to_owned(),
                    task_id: id.to_owned(),
                    text: (!text.is_empty()).then_some(text),
                    request_id: Some(nh_a2a::new_id()),
                })
                .await?;
            match delivered.delivery {
                Delivery::Delivered => println!("Retried."),
                Delivery::Queued => println!("Queued: {node} does not answer now."),
                Delivery::Failed | Delivery::AlreadyAnswered => {
                    println!("The node refused the retry.")
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        TaskCommand::Cancel(arg) => {
            let client = connect(&target(&arg.connection)?).await?;
            let (node, id) = split_ref(&arg.task)?;
            let delivered = client.cancel(node, id).await?;
            match delivered.delivery {
                Delivery::Delivered => println!("Canceled."),
                Delivery::Queued => println!("Queued: the node does not answer now."),
                Delivery::Failed | Delivery::AlreadyAnswered => {
                    println!("The node did not cancel the task (it has ended).")
                }
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn exit_code(state: TaskState) -> ExitCode {
    if state == TaskState::Completed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Prints a task as it changes, until it ends. When the server goes away, it tries again every
/// 2 s and continues where it stopped: the replica has every event, so nothing is lost.
async fn follow(
    target: &Target,
    mut client: Option<Client>,
    mut printer: Printer,
    node: &str,
    task_id: &str,
) -> anyhow::Result<ExitCode> {
    let mut said_lost = false;
    loop {
        let mut current = match client.take() {
            Some(client) => client,
            None => match connect(target).await {
                Ok(client) => {
                    if said_lost {
                        println!("{}  Connected to the server again.", now());
                        said_lost = false;
                    }
                    client
                }
                Err(error) => {
                    if !said_lost {
                        println!(
                            "{}  The server does not answer ({error}). Trying again.",
                            now()
                        );
                        said_lost = true;
                    }
                    tokio::time::sleep(RECONNECT_EVERY).await;
                    continue;
                }
            },
        };
        match follow_once(&mut current, &mut printer, node, task_id).await {
            Ok(Some(state)) => return Ok(exit_code(state)),
            Ok(None) | Err(_) => {
                if !said_lost {
                    println!("{}  Lost the server. Trying again.", now());
                    said_lost = true;
                }
                tokio::time::sleep(RECONNECT_EVERY).await;
            }
        }
    }
}

/// Follows on one connection. `Ok(Some(state))` when the task ended, `Ok(None)` when the
/// connection closed.
async fn follow_once(
    client: &mut Client,
    printer: &mut Printer,
    node: &str,
    task_id: &str,
) -> Result<Option<TaskState>, nh_client::Error> {
    client.subscribe(vec![topic::task(node, task_id)]).await?;
    loop {
        let detail = client.task(node, task_id).await?;
        printer.print(&detail);
        if detail.row.state.is_final() {
            return Ok(Some(detail.row.state));
        }
        if client.next_change().await.is_none() {
            return Ok(None);
        }
    }
}

/// Prints what is new in a task since the last call: each change of state with its time, and
/// each status message (progress lines, errors) below it.
#[derive(Default)]
struct Printer {
    /// The CLI made the task: show `SUBMITTED` also when the first read finds a later state.
    from_start: bool,
    header: bool,
    /// The question that the printer showed the hint for.
    asked: Option<String>,
    state: Option<TaskState>,
    queued: Option<bool>,
    history: usize,
    result: bool,
}

impl Printer {
    fn print(&mut self, detail: &TaskDetail) {
        let row = &detail.row;
        if !self.header {
            self.header = true;
            println!(
                "{}/{}  {}  ({}, {})",
                row.node,
                row.task_id,
                row.title,
                row.project.as_deref().unwrap_or("-"),
                row.harness
            );
            if let Some(parent) = &detail.parent {
                println!("          delegated by {parent}");
            }
            if self.from_start && row.state != TaskState::Submitted {
                println!(
                    "{}  {}",
                    time(&row.created_at),
                    TaskState::Submitted.short()
                );
            }
        }
        if self.queued != Some(row.queued) {
            if row.queued {
                println!(
                    "{}  QUEUED     {} does not answer; the server retries",
                    now(),
                    row.node
                );
            }
            self.queued = Some(row.queued);
        }
        if self.state != Some(row.state) {
            println!("{}  {}", time(&row.updated_at), row.state.short());
            self.state = Some(row.state);
            for child in &detail.children {
                println!(
                    "          child {}/{}  {}  {}",
                    child.node,
                    child.task_id,
                    child.state.short(),
                    child.title
                );
            }
        }
        for message in detail.task.history.iter().skip(self.history) {
            println!("{}", message_line(message));
            if let Some(options) = message
                .parts
                .iter()
                .find_map(|part| part.data.as_ref())
                .and_then(|data| data.get("options"))
                .and_then(Value::as_array)
            {
                for (number, option) in options.iter().enumerate() {
                    println!(
                        "            {}. {}",
                        number + 1,
                        option.as_str().unwrap_or("")
                    );
                }
            }
        }
        if let Some(question) = &detail.question
            && self.asked.as_deref() != Some(question.question_id.as_str())
        {
            self.asked = Some(question.question_id.clone());
            if let Some(permission) = &question.permission {
                println!(
                    "          Permission: {} {}",
                    permission.tool, permission.detail
                );
                println!(
                    "          Answer with: nh task answer {}/{} 1 (allow), 2 (always allow) or 3 (deny)",
                    row.node, row.task_id
                );
            } else {
                println!(
                    "          Answer with: nh task answer {}/{} <text>",
                    row.node, row.task_id
                );
            }
        }
        self.history = self.history.max(detail.task.history.len());
        if row.state.is_final() && !self.result {
            self.result = true;
            print_result(detail);
        }
    }
}

fn message_line(message: &Message) -> String {
    let reason = message
        .meta_str(nh_a2a::ext::key::REASON)
        .map(|reason| format!(" [{reason}]"))
        .unwrap_or_default();
    format!("          {}{}", message.text_content(), reason)
}

fn print_result(detail: &TaskDetail) {
    let Some(result) = detail
        .task
        .artifacts
        .iter()
        .find(|artifact| artifact.name.as_deref() == Some("result"))
    else {
        return;
    };
    for part in &result.parts {
        if let Some(text) = &part.text {
            println!("\nResult:\n{}", text.trim());
        }
        if let Some(data) = &part.data {
            let files = data
                .get("changedFiles")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if files.is_empty() {
                println!("\nNo changed files.");
            } else {
                println!("\nChanged files:");
                for file in files {
                    println!(
                        "  {:<9} {}",
                        file.get("change").and_then(Value::as_str).unwrap_or("?"),
                        file.get("path").and_then(Value::as_str).unwrap_or("?")
                    );
                }
            }
        }
    }
}

/// A time of the protocol as local `HH:MM:SS`.
pub(crate) fn time(text: &str) -> String {
    text.parse::<jiff::Timestamp>()
        .map(|ts| {
            ts.to_zoned(jiff::tz::TimeZone::system())
                .strftime("%H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|_| text.to_owned())
}

fn now() -> String {
    time(&nh_a2a::now())
}

/// The extended card of a node as lines of text, for `nh nodes <node>` and the node page of
/// `nh tui`.
pub(crate) fn card_lines(card: &nh_a2a::types::AgentCard) -> Vec<String> {
    use nh_a2a::ext::{DeviceInfo, ToolInfo, uri};

    let list = |uri: &str, key: &str| -> Vec<Value> {
        card.extension(uri)
            .and_then(|params| params.get(key))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let text = |value: &Value, key: &str| -> String {
        value
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    let mut lines = vec![format!("{}  (card {})", card.name, card.version)];
    if !card.description.is_empty() {
        lines.push(card.description.clone());
    }
    lines.push(String::new());
    if let Some(device) = card
        .extension(uri::DEVICE)
        .and_then(|params| serde_json::from_value::<DeviceInfo>(params.clone()).ok())
    {
        let mut parts = vec![format!("{} {}", device.os, device.arch)];
        if let Some(cpu) = &device.cpu {
            parts.push(cpu.clone());
        }
        if device.cpus > 0 {
            parts.push(format!("{} CPUs", device.cpus));
        }
        if let Some(memory) = device.memory_gb {
            parts.push(format!("{memory} GB"));
        }
        if let Some(gpu) = &device.gpu {
            parts.push(format!("GPU {gpu}"));
        }
        lines.push(format!("Device:    {}", parts.join(", ")));
    }
    let harnesses: Vec<String> = list(uri::HARNESSES, "harnesses")
        .iter()
        .map(|h| format!("{} {}", text(h, "id"), text(h, "version")))
        .collect();
    lines.push(format!("Harnesses: {}", or_none(&harnesses)));
    let profiles: Vec<String> = list(uri::PROFILES, "profiles")
        .iter()
        .filter_map(|p| p.as_str().map(str::to_owned))
        .collect();
    if !profiles.is_empty() {
        lines.push(format!("Profiles:  {}", profiles.join(", ")));
    }
    let tools: Vec<String> = list(uri::TOOLS, "tools")
        .into_iter()
        .filter_map(|t| serde_json::from_value::<ToolInfo>(t).ok())
        .map(|t| match t.version {
            Some(version) => format!("{} {version}", t.name),
            None => t.name,
        })
        .collect();
    if card.extension(uri::TOOLS).is_some() {
        lines.push(format!("Tools:     {}", or_none(&tools)));
    }
    lines.push(String::new());
    lines.push("Skills:".into());
    if card.skills.is_empty() {
        lines.push("  (none)".into());
    }
    for skill in &card.skills {
        let mut line = format!("  {}: {}", skill.id, skill.name);
        if !skill.tags.is_empty() {
            line.push_str(&format!(" [{}]", skill.tags.join(", ")));
        }
        lines.push(line);
        if !skill.description.is_empty() {
            lines.push(format!("    {}", skill.description));
        }
    }
    if card.extension(uri::PROJECTS).is_some() {
        lines.push(String::new());
        lines.push("Projects:".into());
        let projects = list(uri::PROJECTS, "projects");
        if projects.is_empty() {
            lines.push("  (none)".into());
        }
        for project in projects {
            let mut line = format!("  {}: {}", text(&project, "id"), text(&project, "path"));
            let description = text(&project, "description");
            if !description.is_empty() {
                line.push_str(&format!("  - {description}"));
            }
            lines.push(line);
        }
    }
    lines
}

fn or_none(items: &[String]) -> String {
    if items.is_empty() {
        "(none)".into()
    } else {
        items.join(", ")
    }
}
