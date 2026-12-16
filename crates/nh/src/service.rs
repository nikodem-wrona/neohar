//! `nh service install|uninstall|print <server|node>`: starts `nh server` or `nh node` with the
//! session of the person, and again after a crash. A launchd agent on macOS, a systemd user
//! service on Linux, a scheduled task at log-on on Windows.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, bail};
use clap::{Args, Subcommand, ValueEnum};

use crate::dirs;

#[derive(Subcommand)]
pub enum ServiceCommand {
    /// Write the service and start it.
    Install(ServiceArgs),
    /// Stop the service and remove it.
    Uninstall(ServiceArgs),
    /// Print the service file (or command) and change nothing.
    Print(ServiceArgs),
}

#[derive(Args)]
pub struct ServiceArgs {
    role: Role,
    /// The config file that the service gives to nh; default: the default of nh.
    #[arg(long)]
    config: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Role {
    Server,
    Node,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Node => "node",
        }
    }
}

/// What a service starts.
struct Start<'a> {
    role: Role,
    exe: &'a Path,
    config: Option<&'a Path>,
    /// The `PATH`, so the node finds `claude`, `codex` and `tailscale`.
    path: &'a str,
}

impl Start<'_> {
    fn args(&self) -> Vec<String> {
        let mut args = vec![self.exe.display().to_string(), self.role.name().to_owned()];
        if let Some(config) = self.config {
            args.push("--config".into());
            args.push(config.display().to_string());
        }
        args
    }
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The launchd agent of macOS.
fn launchd(start: &Start<'_>, log: &Path) -> String {
    let args: String = start
        .args()
        .iter()
        .map(|arg| format!("    <string>{}</string>\n", xml(arg)))
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{label}</string>
  <key>ProgramArguments</key>
  <array>
{args}  </array>
  <key>EnvironmentVariables</key>
  <dict>
    <key>PATH</key>
    <string>{path}</string>
  </dict>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>StandardErrorPath</key>
  <string>{log}</string>
</dict>
</plist>
"#,
        label = label(start.role),
        path = xml(start.path),
        log = xml(&log.display().to_string()),
    )
}

fn label(role: Role) -> String {
    format!("io.neohar.{}", role.name())
}

/// A word of a systemd command line, in quotes when it needs them.
fn systemd_word(word: &str) -> String {
    if word
        .chars()
        .any(|c| c.is_whitespace() || c == '"' || c == '\\')
    {
        format!("\"{}\"", word.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        word.to_owned()
    }
}

/// The systemd user service of Linux.
fn systemd(start: &Start<'_>) -> String {
    let exec: Vec<String> = start.args().iter().map(|arg| systemd_word(arg)).collect();
    format!(
        "[Unit]\nDescription=neohar {role}\nAfter=network-online.target\nWants=network-online.target\n\n\
         [Service]\nExecStart={exec}\nEnvironment={env}\nRestart=on-failure\nRestartSec=5\n\n\
         [Install]\nWantedBy=default.target\n",
        role = start.role.name(),
        exec = exec.join(" "),
        env = systemd_word(&format!("PATH={}", start.path)),
    )
}

/// The `/TR` of the scheduled task of Windows.
fn windows_command(start: &Start<'_>) -> String {
    start
        .args()
        .iter()
        .map(|arg| {
            if arg.contains(' ') {
                format!("\"{arg}\"")
            } else {
                arg.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn task_name(role: Role) -> String {
    format!("neohar {}", role.name())
}

fn home() -> anyhow::Result<PathBuf> {
    std::env::home_dir().context("no home folder")
}

fn run(program: &str, args: &[&str]) -> anyhow::Result<()> {
    let status = std::process::Command::new(program)
        .args(args)
        .status()
        .with_context(|| format!("could not run {program}"))?;
    if !status.success() {
        bail!("{program} {} ended with {status}", args.join(" "));
    }
    Ok(())
}

fn uid() -> anyhow::Result<String> {
    let output = std::process::Command::new("id")
        .arg("-u")
        .output()
        .context("could not run id -u")?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

pub fn service(command: ServiceCommand) -> anyhow::Result<ExitCode> {
    let (args, action) = match command {
        ServiceCommand::Install(args) => (args, "install"),
        ServiceCommand::Uninstall(args) => (args, "uninstall"),
        ServiceCommand::Print(args) => (args, "print"),
    };
    let exe = std::env::current_exe().context("could not find the nh binary")?;
    let config = args
        .config
        .map(|config| std::path::absolute(&config).unwrap_or(config));
    let path = std::env::var("PATH").unwrap_or_default();
    let start = Start {
        role: args.role,
        exe: &exe,
        config: config.as_deref(),
        path: &path,
    };
    let role = args.role.name();

    if cfg!(target_os = "macos") {
        let file = home()?
            .join("Library/LaunchAgents")
            .join(format!("{}.plist", label(args.role)));
        let log = dirs::data().join(format!("{role}.log"));
        let text = launchd(&start, &log);
        let domain = format!("gui/{}", uid()?);
        let file_text = file.display().to_string();
        match action {
            "print" => print!("{text}"),
            "install" => {
                std::fs::create_dir_all(dirs::data())?;
                std::fs::create_dir_all(file.parent().context("no folder")?)?;
                std::fs::write(&file, text)?;
                let _ = run("launchctl", &["bootout", &domain, &file_text]);
                run("launchctl", &["bootstrap", &domain, &file_text])?;
                println!(
                    "Installed {file_text}. nh {role} runs now; its log is {}.",
                    log.display()
                );
            }
            _ => {
                let _ = run("launchctl", &["bootout", &domain, &file_text]);
                if file.exists() {
                    std::fs::remove_file(&file)?;
                }
                println!("Removed {file_text}.");
            }
        }
    } else if cfg!(windows) {
        let name = task_name(args.role);
        let command = windows_command(&start);
        match action {
            "print" => println!(
                "schtasks /Create /TN \"{name}\" /SC ONLOGON /RL LIMITED /F /TR '{command}'"
            ),
            "install" => {
                run(
                    "schtasks",
                    &[
                        "/Create", "/TN", &name, "/SC", "ONLOGON", "/RL", "LIMITED", "/F", "/TR",
                        &command,
                    ],
                )?;
                run("schtasks", &["/Run", "/TN", &name])?;
                println!("Installed the task {name:?}. nh {role} runs now and at each log-on.");
            }
            _ => {
                let _ = run("schtasks", &["/End", "/TN", &name]);
                run("schtasks", &["/Delete", "/TN", &name, "/F"])?;
                println!("Removed the task {name:?}.");
            }
        }
    } else {
        let unit = format!("neohar-{role}.service");
        let file = home()?.join(".config/systemd/user").join(&unit);
        let text = systemd(&start);
        match action {
            "print" => print!("{text}"),
            "install" => {
                std::fs::create_dir_all(file.parent().context("no folder")?)?;
                std::fs::write(&file, text)?;
                run("systemctl", &["--user", "daemon-reload"])?;
                run("systemctl", &["--user", "enable", "--now", &unit])?;
                println!(
                    "Installed {}. nh {role} runs now. To keep it running without a log-in \
                     (for example on the Pi), run: sudo loginctl enable-linger $USER",
                    file.display()
                );
            }
            _ => {
                let _ = run("systemctl", &["--user", "disable", "--now", &unit]);
                if file.exists() {
                    std::fs::remove_file(&file)?;
                }
                let _ = run("systemctl", &["--user", "daemon-reload"]);
                println!("Removed {}.", file.display());
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start<'a>(exe: &'a Path, config: Option<&'a Path>) -> Start<'a> {
        Start {
            role: Role::Node,
            exe,
            config,
            path: "/opt/homebrew/bin:/usr/bin",
        }
    }

    #[test]
    fn writes_a_launchd_agent() {
        let text = launchd(
            &start(
                Path::new("/usr/local/bin/nh"),
                Some(Path::new("/a & b/node.toml")),
            ),
            Path::new("/log/node.log"),
        );
        assert!(text.contains("<string>io.neohar.node</string>"));
        assert!(text.contains("<string>/usr/local/bin/nh</string>\n    <string>node</string>"));
        assert!(text.contains("<string>/a &amp; b/node.toml</string>"));
        assert!(text.contains("<string>/opt/homebrew/bin:/usr/bin</string>"));
    }

    #[test]
    fn writes_a_systemd_service() {
        let text = systemd(&start(
            Path::new("/home/pi/bin/nh"),
            Some(Path::new("/home/pi/my config/node.toml")),
        ));
        assert!(
            text.contains(
                "ExecStart=/home/pi/bin/nh node --config \"/home/pi/my config/node.toml\""
            )
        );
        assert!(text.contains("Environment=PATH=/opt/homebrew/bin:/usr/bin"));
        assert!(text.contains("WantedBy=default.target"));
    }

    #[test]
    fn writes_a_windows_command() {
        let text = windows_command(&start(Path::new(r"C:\Program Files\nh\nh.exe"), None));
        assert_eq!(text, r#""C:\Program Files\nh\nh.exe" node"#);
    }
}
