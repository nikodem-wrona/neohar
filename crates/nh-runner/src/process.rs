//! A harness process with its whole tree: in its own process group on Unix, in a job object
//! on Windows, so a cancel kills the harness and everything that it started.

use tokio::process::{Child, Command};

/// Puts the child in a new process group (Unix). On Windows, [`guard`] puts it in a job object.
pub(crate) fn own_group(command: &mut Command) {
    #[cfg(unix)]
    command.process_group(0);
    command.kill_on_drop(true);
}

/// What holds the tree of a child: its job object on Windows, nothing on Unix (the process
/// group is enough). Dropping the job kills every process in it.
pub(crate) struct Guard {
    #[cfg(windows)]
    _job: Option<win32job::Job>,
}

impl Guard {
    /// Ends the guard: on Windows this kills what is left in the job.
    fn end(self) {}
}

/// Makes the [`Guard`] of a child that just started.
#[cfg(windows)]
pub(crate) fn guard(child: &Child) -> Guard {
    let job = (|| {
        let mut limits = win32job::ExtendedLimitInfo::new();
        limits.limit_kill_on_job_close();
        let job = match win32job::Job::create_with_limit_info(&limits) {
            Ok(job) => job,
            Err(error) => {
                tracing::warn!(%error, "could not make a job object: a cancel kills the harness only");
                return None;
            }
        };
        let handle = child.raw_handle()? as isize;
        if let Err(error) = job.assign_process(handle) {
            tracing::warn!(%error, "could not put the harness in a job object");
            return None;
        }
        Some(job)
    })();
    Guard { _job: job }
}

#[cfg(not(windows))]
pub(crate) fn guard(_child: &Child) -> Guard {
    Guard {}
}

/// Kills the tree of `child`: `TERM` to its process group, then `KILL` (Unix); the job
/// object (Windows).
pub(crate) async fn kill_tree(child: &mut Child, guard: Guard) {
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
    guard.end();
    let _ = child.kill().await;
}

/// The program to start. On Windows, a bare name like `codex` finds `codex.exe` or the
/// `codex.cmd` of npm on the `PATH`, since Windows does not try `.cmd` by itself.
pub(crate) fn resolve(program: &std::path::Path) -> std::path::PathBuf {
    if !cfg!(windows) || program.components().count() > 1 || program.extension().is_some() {
        return program.to_owned();
    }
    let Some(path) = std::env::var_os("PATH") else {
        return program.to_owned();
    };
    for dir in std::env::split_paths(&path) {
        for extension in ["exe", "cmd", "bat"] {
            let candidate = dir.join(program).with_extension(extension);
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    program.to_owned()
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
    env: &[(String, String)],
    mut cancel: tokio::sync::watch::Receiver<bool>,
    mut on_line: impl FnMut(&str),
) -> Result<Option<Ended>, String> {
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    let mut command = Command::new(resolve(program));
    command
        .args(args)
        .envs(env.iter().map(|(key, value)| (key, value)))
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    own_group(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| format!("could not start {}: {error}", program.display()))?;
    let guard = guard(&child);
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
        kill_tree(&mut child, guard).await;
        return Err("no stdout".into());
    };
    let mut lines = BufReader::new(stdout).lines();
    loop {
        tokio::select! {
            () = cancelled(&mut cancel) => {
                kill_tree(&mut child, guard).await;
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
            kill_tree(&mut child, guard).await;
            return Ok(None);
        }
    };
    // The harness ended: what it left running ends with it (Windows).
    guard.end();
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
    program_version(program, &["--version"]).await
}

/// The version that `program <args>` prints: the first word that starts with a digit, on stdout
/// or else on stderr. `None` when the program does not start, fails or takes 10 s.
pub async fn program_version(program: &std::path::Path, args: &[&str]) -> Option<String> {
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        Command::new(resolve(program))
            .args(args)
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let text = if stdout.trim().is_empty() {
        stderr
    } else {
        stdout
    };
    text.split_whitespace()
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))
        .map(|word| word.trim_end_matches(|c: char| !c.is_ascii_alphanumeric()))
        .or_else(|| text.split_whitespace().next())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    /// A cancel ends a run that sleeps, on every platform.
    #[tokio::test]
    async fn cancel_ends_a_sleeping_run() {
        let dir = tempfile::tempdir().unwrap();
        let (program, args): (&str, Vec<String>) = if cfg!(windows) {
            (
                "cmd",
                vec!["/C".into(), "ping -n 30 127.0.0.1 > nul".into()],
            )
        } else {
            ("sh", vec!["-c".into(), "sleep 30 & wait".into()])
        };
        let (cancel_tx, cancel) = tokio::sync::watch::channel(false);
        let started = Instant::now();
        let (ended, _) = tokio::join!(
            super::run_lines(
                std::path::Path::new(program),
                &args,
                dir.path(),
                "",
                &[],
                cancel,
                |_| {}
            ),
            async {
                tokio::time::sleep(Duration::from_millis(300)).await;
                cancel_tx.send(true).unwrap();
            }
        );
        assert!(matches!(ended, Ok(None)));
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
