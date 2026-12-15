//! The tailnet address of this device (D01): `listen = "tailnet:<port>"` in `server.toml` and
//! `node.toml` becomes `<tailnet IPv4>:<port>`, so nothing listens outside the tailnet.
//!
//! Kept from the old `nh-web/src/tailscale.rs`: where the CLI is (the `PATH`, then the app on
//! macOS), and the read of `tailscale status --json`.

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context as _, bail};
use serde_json::Value;

/// The CLI in the app of Tailscale on macOS, when no `tailscale` is on the `PATH`.
const APP_CLI: &str = "/Applications/Tailscale.app/Contents/MacOS/Tailscale";

/// Turns a `listen` value into a socket address.
pub fn resolve(listen: &str) -> anyhow::Result<SocketAddr> {
    if let Some(port) = listen.strip_prefix("tailnet:") {
        let port: u16 = port
            .parse()
            .with_context(|| format!("listen = {listen:?}: the port is not a number"))?;
        let ip = tailnet_ip()?;
        return Ok(SocketAddr::new(ip, port));
    }
    listen
        .parse()
        .with_context(|| format!("listen = {listen:?}: use \"tailnet:<port>\" or \"<ip>:<port>\""))
}

/// The first IPv4 of `Self.TailscaleIPs` in `tailscale status --json`.
fn tailnet_ip() -> anyhow::Result<IpAddr> {
    let cli = find_cli()
        .context("tailscale is not installed: install it, or set listen to <ip>:<port>")?;
    let output = Command::new(&cli)
        .args(["status", "--json"])
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .with_context(|| format!("could not run {}", cli.display()))?;
    // A stopped daemon exits with an error and still prints the state.
    let text = String::from_utf8_lossy(&output.stdout);
    let Some(ip) = parse_status(&text)? else {
        bail!(
            "tailscale has no address for this device: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    };
    Ok(ip)
}

/// Reads `BackendState` and `Self.TailscaleIPs`.
fn parse_status(text: &str) -> anyhow::Result<Option<IpAddr>> {
    let json: Value = serde_json::from_str(text).context("tailscale status gave no JSON")?;
    let state = json
        .get("BackendState")
        .and_then(Value::as_str)
        .unwrap_or("");
    if state != "Running" {
        bail!("tailscale is not running (state {state:?}): start it and sign in");
    }
    Ok(json
        .pointer("/Self/TailscaleIPs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(|ip| ip.parse::<IpAddr>().ok())
        .find(IpAddr::is_ipv4))
}

fn find_cli() -> Option<PathBuf> {
    std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .map(|dir| dir.join("tailscale"))
        .find(|candidate| is_program(candidate))
        .or_else(|| {
            let app = PathBuf::from(APP_CLI);
            is_program(&app).then_some(app)
        })
}

fn is_program(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        path.metadata()
            .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_addresses() {
        assert_eq!(resolve("127.0.0.1:7700").unwrap().port(), 7700);
        assert!(resolve("pi:7700").is_err());
        assert!(resolve("tailnet:x").is_err());
    }

    #[test]
    fn reads_status() {
        let running =
            r#"{"BackendState":"Running","Self":{"TailscaleIPs":["fd7a:115c::1","100.64.0.7"]}}"#;
        assert_eq!(
            parse_status(running).unwrap(),
            Some("100.64.0.7".parse().unwrap())
        );
        assert!(parse_status(r#"{"BackendState":"Stopped"}"#).is_err());
        assert!(parse_status("no").is_err());
    }
}
