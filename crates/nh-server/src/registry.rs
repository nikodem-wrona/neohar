//! The registry of the node cards for agents: `POST /registry`, JSON-RPC 2.0 with the token of a
//! node (protocol section 9). The `find_nodes` and `get_node_card` tools of a node read it.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use nh_a2a::ext::{FindNodes, NodeCardRequest, NodeSummary, SkillSummary, code, registry};
use nh_a2a::rpc::{self, Error as RpcError};
use nh_a2a::types::AgentCard;
use serde_json::Value;

use crate::Inner;

pub(crate) async fn handle(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok());
    if !inner
        .config
        .nodes
        .iter()
        .any(|node| nh_a2a::bearer_matches(auth, &node.token))
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let request: rpc::Request = match serde_json::from_slice(&body) {
        Ok(request) => request,
        Err(error) => {
            return Json(rpc::Response::err(
                Value::Null,
                RpcError::new(code::PARSE_ERROR, error.to_string()),
            ))
            .into_response();
        }
    };
    let id = request.id.clone().unwrap_or(Value::Null);
    let params = if request.params.is_null() {
        serde_json::json!({})
    } else {
        request.params
    };
    let result = match request.method.as_str() {
        registry::FIND => parse::<FindNodes>(params)
            .and_then(|find| self::find(&inner, &find).map_err(internal))
            .and_then(|list| serde_json::to_value(list).map_err(internal)),
        registry::CARD => parse::<NodeCardRequest>(params)
            .and_then(|request| card(&inner, &request.node))
            .and_then(|card| serde_json::to_value(card).map_err(internal)),
        other => Err(RpcError::new(
            code::METHOD_NOT_FOUND,
            format!("no method {other}"),
        )),
    };
    let response = match result {
        Ok(value) => rpc::Response::ok(id, value),
        Err(error) => rpc::Response::err(id, error),
    };
    Json(response).into_response()
}

fn parse<T: serde::de::DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    serde_json::from_value(params)
        .map_err(|error| RpcError::new(code::INVALID_PARAMS, error.to_string()))
}

fn internal(error: impl std::fmt::Display) -> RpcError {
    tracing::error!(%error, "internal error");
    RpcError::new(code::INTERNAL, error.to_string())
}

/// The nodes of the registry. With tags, only the nodes with a skill that has one of them
/// (letter case does not matter).
pub(crate) fn find(inner: &Inner, find: &FindNodes) -> Result<Vec<NodeSummary>, nh_store::Error> {
    let (rows, records) = {
        let store = inner.store();
        (store.node_rows()?, store.nodes()?)
    };
    let wanted: Vec<String> = find
        .tags
        .iter()
        .flatten()
        .map(|tag| tag.to_lowercase())
        .collect();
    let mut out = Vec::new();
    for row in rows {
        let card = records
            .iter()
            .find(|record| record.node_id == row.node)
            .and_then(|record| record.card.as_ref());
        let skills: Vec<SkillSummary> = card
            .map(|card| {
                card.skills
                    .iter()
                    .map(|skill| SkillSummary {
                        id: skill.id.clone(),
                        name: skill.name.clone(),
                        tags: skill.tags.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !wanted.is_empty()
            && !skills
                .iter()
                .flat_map(|skill| &skill.tags)
                .any(|tag| wanted.contains(&tag.to_lowercase()))
        {
            continue;
        }
        out.push(NodeSummary {
            node: row.node,
            description: row.description,
            skills,
            harnesses: row.harnesses,
            online: row.online,
            busy: row.busy > 0,
        });
    }
    Ok(out)
}

/// The extended card of a node, as the registry has it.
pub(crate) fn card(inner: &Inner, node: &str) -> Result<AgentCard, RpcError> {
    if inner.config.node(node).is_none() {
        return Err(RpcError::new(
            code::UNKNOWN_NODE,
            format!("no node {node:?} in server.toml"),
        ));
    }
    let record = inner.store().node(node).map_err(internal)?;
    record.and_then(|record| record.card).ok_or_else(|| {
        RpcError::new(
            code::NODE_OFFLINE,
            format!("the server has no card of {node} yet: the node was not online since"),
        )
    })
}
