//! A harness process in its own process group, so a cancel kills the whole tree.

use tokio::process::{Child, Command};

/// Puts the child in a new process group (Unix). Windows job objects come with slice 5.
pub(crate) fn own_group(command: &mut Command) {
    #[cfg(unix)]
    command.process_group(0);
    command.kill_on_drop(true);
}

/// Sends `TERM` to the process group of `child`, then kills the child.
pub(crate) async fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    if let Some(pid) = child
        .id()
        .and_then(|id| i32::try_from(id).ok())
        .and_then(rustix::process::Pid::from_raw)
    {
        let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::TERM);
        let ended = tokio::time::timeout(std::time::Duration::from_secs(3), child.wait()).await;
        // The group can outlive its leader: kill what is left.
        let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
        if ended.is_ok() {
            return;
        }
    }
    let _ = child.kill().await;
}

/// How the process of a run ended.
pub(crate) struct Ended {
    pub exit_ok: bool,
    pub status: Option<std::process::ExitStatus>,
    pub stderr: String,
}

/// Runs `program` with `args` in `folder`, writes `prompt` to its stdin, and gives each stdout
/// line to `on_line`. `None` when `cancel` became `true`: then the process tree is killed.
pub(crate) async fn run_lines(
    program: &std::path::Path,
    args: &[String],
    folder: &std::path::Path,
    prompt: &str,
    mut cancel: tokio::sync::watch::Receiver<bool>,
    mut on_line: impl FnMut(&str),
) -> Result<Option<Ended>, String> {
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    own_group(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| format!("could not start {}: {error}", program.display()))?;
    // The prompt goes through stdin, so a prompt that starts with `-` is not a flag.
    if let Some(mut stdin) = child.stdin.take() {
        let prompt = prompt.to_owned();
        tokio::spawn(async move {
            let _ = stdin.write_all(prompt.as_bytes()).await;
            let _ = stdin.shutdown().await;
        });
    }
    let stderr = child.stderr.take().map(|mut stderr| {
        tokio::spawn(async move {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text).await;
            text
        })
    });
    let Some(stdout) = child.stdout.take() else {
        kill_tree(&mut child).await;
        return Err("no stdout".into());
    };
    let mut lines = BufReader::new(stdout).lines();
    loop {
        tokio::select! {
            () = cancelled(&mut cancel) => {
                kill_tree(&mut child).await;
                return Ok(None);
            }
            line = lines.next_line() => match line {
                Ok(Some(line)) => on_line(&line),
                Ok(None) | Err(_) => break,
            },
        }
    }
    let status = tokio::select! {
        status = child.wait() => status.ok(),
        () = cancelled(&mut cancel) => {
            kill_tree(&mut child).await;
            return Ok(None);
        }
    };
    let stderr = match stderr {
        Some(handle) => handle.await.unwrap_or_default(),
        None => String::new(),
    };
    Ok(Some(Ended {
        exit_ok: status.is_some_and(|status| status.success()),
        status,
        stderr,
    }))
}

/// Ends when `cancel` becomes `true`. A dropped sender can cancel nothing: then it never ends.
pub(crate) async fn cancelled(cancel: &mut tokio::sync::watch::Receiver<bool>) {
    if cancel.wait_for(|cancelled| *cancelled).await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// The version that `<program> --version` prints: the first word that starts with a digit.
pub(crate) async fn version(program: &std::path::Path) -> Option<String> {
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        Command::new(program)
            .arg("--version")
            .stdin(std::process::Stdio::null())
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.split_whitespace()
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))
        .or_else(|| text.split_whitespace().next())
        .map(str::to_owned)
}
