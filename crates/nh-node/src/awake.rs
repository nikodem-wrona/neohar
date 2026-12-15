//! The sleep assertion of a node while a task runs: `caffeinate -i` on macOS, and
//! `SetThreadExecutionState` (through `keepawake`, on a thread of its own) on Windows. Linux
//! nodes (the Pi) do not sleep. Dropping an [`Awake`] lets the device sleep again.

/// A sleep assertion that holds until it is dropped.
pub(crate) struct Awake {
    #[cfg(target_os = "macos")]
    _child: tokio::process::Child,
    /// Dropping it ends the thread that holds the assertion.
    #[cfg(windows)]
    _stop: std::sync::mpsc::Sender<()>,
}

impl Awake {
    #[cfg(target_os = "macos")]
    pub(crate) fn start() -> Option<Self> {
        // `-w`: caffeinate also ends when the node ends.
        let child = tokio::process::Command::new("caffeinate")
            .args(["-i", "-w", &std::process::id().to_string()])
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn();
        match child {
            Ok(child) => Some(Self { _child: child }),
            Err(error) => {
                tracing::warn!(%error, "could not start caffeinate");
                None
            }
        }
    }

    /// The execution state of Windows belongs to a thread: one thread holds it and ends when
    /// the sender is dropped.
    #[cfg(windows)]
    pub(crate) fn start() -> Option<Self> {
        let (stop, wait) = std::sync::mpsc::channel::<()>();
        let spawned = std::thread::Builder::new()
            .name("neohar-awake".into())
            .spawn(move || {
                let awake = keepawake::Builder::default()
                    .idle(true)
                    .reason("A neohar task runs")
                    .app_name("neohar")
                    .app_reverse_domain("io.neohar")
                    .create();
                if let Err(error) = &awake {
                    tracing::warn!(%error, "could not keep the device awake");
                }
                let _ = wait.recv();
                drop(awake);
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start the thread of the sleep assertion");
            return None;
        }
        Some(Self { _stop: stop })
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    pub(crate) fn start() -> Option<Self> {
        None
    }
}
