//! The public node card (protocol section 3). The extended card and detection of tools and
//! hardware come with slice 6.

use nh_a2a::ext::uri;
use nh_a2a::types::{AgentCapabilities, AgentCard, AgentExtension, AgentInterface, AgentSkill};
use serde_json::json;

use crate::Inner;

pub(crate) fn public(inner: &Inner) -> AgentCard {
    let config = &inner.config;
    let mut harnesses: Vec<_> = inner
        .harnesses
        .iter()
        .map(|(id, harness)| json!({"id": id, "version": harness.version}))
        .collect();
    harnesses.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    let mut card = AgentCard {
        name: config.id.clone(),
        description: config.description.clone(),
        version: String::new(),
        supported_interfaces: vec![AgentInterface {
            url: format!("{}/a2a", config.url()),
            protocol_binding: "JSONRPC".into(),
            protocol_version: "1.0".into(),
        }],
        capabilities: AgentCapabilities {
            streaming: false,
            push_notifications: true,
            extended_agent_card: false,
            extensions: vec![
                ext(uri::EVENTS, false, None),
                ext(uri::TASK, true, None),
                ext(uri::HARNESSES, false, Some(json!({"harnesses": harnesses}))),
            ],
        },
        security_schemes: Some(json!({"bearer": {"httpAuthSecurityScheme": {"scheme": "Bearer"}}})),
        security_requirements: Some(json!([{"schemes": {"bearer": {}}}])),
        default_input_modes: vec!["text/plain".into()],
        default_output_modes: vec!["text/plain".into(), "application/json".into()],
        skills: config.skills.iter().map(AgentSkill::from).collect(),
    };
    // The version is a hash of the rest, so it changes only when the card changes.
    let text = serde_json::to_string(&card).unwrap_or_default();
    card.version = format!("{:016x}", fnv1a(text.as_bytes()));
    card
}

fn ext(uri: &str, required: bool, params: Option<serde_json::Value>) -> AgentExtension {
    AgentExtension {
        uri: uri.into(),
        required,
        params,
    }
}

/// FNV-1a, 64 bit: a stable hash with no dependency.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}
