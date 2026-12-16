//! The text of a node card, for the CLI, `nh tui` and the native apps.

use serde_json::Value;

/// The extended card of a node as lines of text, for `nh nodes <node>`, the node page of
/// `nh tui` and the node page of the apps.
pub fn card_lines(card: &nh_a2a::types::AgentCard) -> Vec<String> {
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
