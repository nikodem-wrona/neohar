//! Where neohar keeps its files. `NEOHAR_CONFIG_DIR` and `NEOHAR_DATA_DIR` replace the
//! defaults (the tests set both).

use std::path::PathBuf;

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from)
}

fn from_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// `~/.config/neohar` (or `$XDG_CONFIG_HOME/neohar`).
pub fn config() -> PathBuf {
    from_env("NEOHAR_CONFIG_DIR").unwrap_or_else(|| {
        from_env("XDG_CONFIG_HOME")
            .unwrap_or_else(|| home().join(".config"))
            .join("neohar")
    })
}

/// The data folder of the platform: `~/Library/Application Support/neohar` on macOS,
/// `$XDG_DATA_HOME/neohar` or `~/.local/share/neohar` elsewhere.
pub fn data() -> PathBuf {
    from_env("NEOHAR_DATA_DIR").unwrap_or_else(|| {
        if cfg!(target_os = "macos") {
            home().join("Library/Application Support/neohar")
        } else {
            from_env("XDG_DATA_HOME")
                .unwrap_or_else(|| home().join(".local/share"))
                .join("neohar")
        }
    })
}
