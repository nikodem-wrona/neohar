//! Detection of the tools and the hardware of the device, for the extended card (protocol
//! section 3). The node detects at start and then every hour.

use std::path::Path;

use nh_a2a::ext::{DeviceInfo, ToolInfo};

/// The tools that the node looks for, with the arguments that print their version.
const KNOWN: &[(&str, &[&str])] = &[
    ("git", &["--version"]),
    ("gh", &["--version"]),
    ("python3", &["--version"]),
    ("node", &["--version"]),
    ("bun", &["--version"]),
    ("deno", &["--version"]),
    ("cargo", &["--version"]),
    ("go", &["version"]),
    ("java", &["-version"]),
    ("dotnet", &["--version"]),
    ("swift", &["--version"]),
    ("docker", &["--version"]),
    ("ffmpeg", &["-version"]),
];

/// What the node found.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Detected {
    pub tools: Vec<ToolInfo>,
    pub device: DeviceInfo,
}

/// Finds the known tools and the `extra` names of `node.toml`, and the hardware.
pub(crate) async fn detect(extra: &[String]) -> Detected {
    let (tools, device) = tokio::join!(tools(extra), device());
    Detected { tools, device }
}

async fn tools(extra: &[String]) -> Vec<ToolInfo> {
    let mut checks = tokio::task::JoinSet::new();
    for (name, args) in KNOWN {
        checks.spawn(async move {
            nh_runner::program_version(Path::new(name), args)
                .await
                .map(|version| ToolInfo {
                    name: (*name).to_owned(),
                    version: Some(version),
                })
        });
    }
    for name in extra {
        if KNOWN.iter().any(|(known, _)| known == name) {
            continue;
        }
        let name = name.clone();
        // An extra name stays on the card also when it does not print a version (`unity`).
        checks.spawn(async move {
            let version = nh_runner::program_version(Path::new(&name), &["--version"]).await;
            Some(ToolInfo { name, version })
        });
    }
    let mut found: Vec<ToolInfo> = checks.join_all().await.into_iter().flatten().collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// What the node knows without running a program: the OS, the architecture and the CPUs.
pub(crate) fn basic_device() -> DeviceInfo {
    let cpus = std::thread::available_parallelism()
        .ok()
        .and_then(|n| u32::try_from(n.get()).ok())
        .unwrap_or(0);
    DeviceInfo {
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        cpus,
        ..DeviceInfo::default()
    }
}

async fn device() -> DeviceInfo {
    let (cpu, memory_gb, gpu) = hardware().await;
    DeviceInfo {
        cpu,
        memory_gb,
        gpu,
        ..basic_device()
    }
}

/// Bytes to gigabytes, with one decimal.
fn gigabytes(bytes: u64) -> f64 {
    // The value is at most a few TB: the cast keeps it exact enough.
    #[allow(clippy::cast_precision_loss)]
    let gb = bytes as f64 / 1_073_741_824.0;
    (gb * 10.0).round() / 10.0
}

/// The output of a command, trimmed; `None` when it fails or prints nothing.
async fn output(program: &str, args: &[&str]) -> Option<String> {
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        tokio::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success() && !text.is_empty()).then_some(text)
}

#[cfg(target_os = "linux")]
async fn hardware() -> (Option<String>, Option<f64>, Option<String>) {
    let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let cpu = cpu_from_cpuinfo(&cpuinfo);
    let memory = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| memory_from_meminfo(&text));
    let gpu = match output("nvidia-smi", &["--query-gpu=name", "--format=csv,noheader"]).await {
        Some(text) => text.lines().next().map(str::to_owned),
        None => None,
    };
    (cpu, memory, gpu)
}

#[cfg(target_os = "macos")]
async fn hardware() -> (Option<String>, Option<f64>, Option<String>) {
    let cpu = output("sysctl", &["-n", "machdep.cpu.brand_string"]).await;
    let memory = output("sysctl", &["-n", "hw.memsize"])
        .await
        .and_then(|text| text.parse::<u64>().ok())
        .map(gigabytes);
    // On Apple silicon the GPU is part of the chip; `system_profiler` names it.
    let gpu = output("system_profiler", &["SPDisplaysDataType"])
        .await
        .and_then(|text| field(&text, "Chipset Model:"));
    (cpu, memory, gpu)
}

#[cfg(windows)]
async fn hardware() -> (Option<String>, Option<f64>, Option<String>) {
    let query = |class: &str, property: &str| {
        format!("(Get-CimInstance {class} | Select-Object -First 1).{property}")
    };
    let powershell = |script: String| async move {
        output(
            "powershell",
            &["-NoProfile", "-NonInteractive", "-Command", &script],
        )
        .await
    };
    let cpu = powershell(query("Win32_Processor", "Name")).await;
    let memory = powershell(query("Win32_ComputerSystem", "TotalPhysicalMemory"))
        .await
        .and_then(|text| text.parse::<u64>().ok())
        .map(gigabytes);
    let gpu = powershell(query("Win32_VideoController", "Name")).await;
    (cpu, memory, gpu)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
async fn hardware() -> (Option<String>, Option<f64>, Option<String>) {
    (None, None, None)
}

/// The value after `label` on the first line that has it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn field(text: &str, label: &str) -> Option<String> {
    text.lines()
        .find_map(|line| line.trim().strip_prefix(label))
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn cpu_from_cpuinfo(text: &str) -> Option<String> {
    // x86 has `model name`; arm64 (the Pi) has `Model` for the board and no CPU name.
    text.lines()
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            matches!(key.trim(), "model name" | "Model").then(|| value.trim().to_owned())
        })
        .filter(|value| !value.is_empty())
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn memory_from_meminfo(text: &str) -> Option<f64> {
    let line = text.lines().find(|line| line.starts_with("MemTotal:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(gigabytes(kb * 1024))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_linux_hardware_files() {
        let cpuinfo = "processor\t: 0\nmodel name\t: AMD Ryzen 9 7950X\n";
        assert_eq!(
            cpu_from_cpuinfo(cpuinfo).as_deref(),
            Some("AMD Ryzen 9 7950X")
        );
        let pi =
            "processor\t: 0\nBogoMIPS\t: 108.00\n\nModel\t\t: Raspberry Pi 5 Model B Rev 1.0\n";
        assert_eq!(
            cpu_from_cpuinfo(pi).as_deref(),
            Some("Raspberry Pi 5 Model B Rev 1.0")
        );
        let meminfo = "MemTotal:        8245068 kB\nMemFree:  1 kB\n";
        assert_eq!(memory_from_meminfo(meminfo), Some(7.9));
        let profile =
            "Graphics/Displays:\n\n    Apple M3 Pro:\n\n      Chipset Model: Apple M3 Pro\n";
        assert_eq!(
            field(profile, "Chipset Model:").as_deref(),
            Some("Apple M3 Pro")
        );
    }

    #[tokio::test]
    async fn keeps_an_extra_tool_without_a_version() {
        let found = detect(&["no-such-tool-of-neohar".into()]).await;
        let extra = found
            .tools
            .iter()
            .find(|tool| tool.name == "no-such-tool-of-neohar")
            .expect("the extra tool");
        assert_eq!(extra.version, None);
        assert!(!found.device.os.is_empty());
        assert!(found.device.cpus > 0);
    }
}
