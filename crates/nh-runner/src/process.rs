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
