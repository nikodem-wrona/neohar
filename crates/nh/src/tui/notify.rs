//! Tells the person about a new question or a task that ended: the terminal bell everywhere,
//! and a native notification on macOS.

use std::io::Write as _;

use super::app::Alert;

pub fn alert(alert: &Alert) {
    let mut stdout = std::io::stdout();
    let _ = stdout.write_all(b"\x07");
    let _ = stdout.flush();
    if cfg!(target_os = "macos") {
        let script = format!(
            "display notification {} with title {}",
            applescript_string(&alert.body),
            applescript_string(&format!("neohar: {}", alert.title))
        );
        let child = tokio::process::Command::new("osascript")
            .args(["-e", &script])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        if let Ok(mut child) = child {
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
        }
    }
}

/// A string literal of AppleScript.
fn applescript_string(text: &str) -> String {
    let escaped = text
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    format!("\"{escaped}\"")
}

#[cfg(test)]
mod tests {
    #[test]
    fn quotes_cannot_end_the_string() {
        assert_eq!(
            super::applescript_string("a \"b\" \\ c\nd"),
            "\"a \\\"b\\\" \\\\ cd\""
        );
    }
}
