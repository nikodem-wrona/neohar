//! The node card (protocol section 3): the public card, and the extended card that adds the
//! projects, the tools, the device and the profiles. Both carry the same `version`: a hash of
//! the extended card, so a reader of the public card knows when the extended card changed.

use nh_a2a::ext::uri;
use nh_a2a::types::{AgentCapabilities, AgentCard, AgentExtension, AgentInterface, AgentSkill};
use serde_json::json;

use crate::Inner;

/// The public card: what anyone with the token of the node may read.
pub(crate) fn public(inner: &Inner) -> AgentCard {
    let mut card = extended(inner);
    card.capabilities.extensions.retain(|ext| {
        ![uri::PROJECTS, uri::TOOLS, uri::DEVICE, uri::PROFILES].contains(&ext.uri.as_str())
    });
    card
}

/// The extended card (`GetExtendedAgentCard`).
pub(crate) fn extended(inner: &Inner) -> AgentCard {
    let config = &inner.config;
    let mut harnesses: Vec<_> = inner
        .harnesses
        .iter()
        .map(|(id, harness)| {
            if *id == "gemini" {
                json!({"id": id, "cli": "agy", "version": harness.version,
                       "mcp": config.harnesses.gemini_mcp})
            } else {
                json!({"id": id, "version": harness.version})
            }
        })
        .collect();
    harnesses.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    let projects: Vec<_> = config
        .projects
        .iter()
        .map(|project| {
            json!({
                "id": project.id,
                "path": project.path.display().to_string(),
                "description": project.description,
            })
        })
        .collect();
    let detected = inner.detected();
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
            extended_agent_card: true,
            extensions: vec![
                ext(uri::EVENTS, false, None),
                ext(uri::QUESTION, false, None),
                ext(uri::TASK, true, None),
                ext(uri::HARNESSES, false, Some(json!({"harnesses": harnesses}))),
                ext(uri::PROJECTS, false, Some(json!({"projects": projects}))),
                ext(uri::TOOLS, false, Some(json!({"tools": detected.tools}))),
                ext(uri::DEVICE, false, Some(json!(detected.device))),
                ext(
                    uri::PROFILES,
                    false,
                    Some(json!({
                        "profiles": config.profiles.allowed,
                        "custom": config.profiles.custom,
                    })),
                ),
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
