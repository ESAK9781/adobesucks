//! First-run setup persistence & runner for installing the `adobesucks` CLI and
//! system file explorer right-click PDF context actions directly from the desktop app.

use std::path::PathBuf;
use std::process::Command;

/// Path to the per-user first-run completion marker (`setup.json`).
pub fn setup_marker_path() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        Some(home.join("Library/Application Support/adobesucks/setup.json"))
    }
    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from)?;
        Some(appdata.join("adobesucks").join("setup.json"))
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
            return Some(xdg.join("adobesucks/setup.json"));
        }
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        Some(home.join(".config/adobesucks/setup.json"))
    }
}

/// Returns `true` when the first-run setup popup should be shown.
pub fn is_first_run() -> bool {
    if cfg!(test) {
        return false;
    }
    if matches!(
        std::env::var("ADOBESUCKS_SKIP_SETUP").as_deref().map(str::trim),
        Ok("1" | "true" | "TRUE" | "yes" | "YES")
    ) {
        return false;
    }
    match setup_marker_path() {
        Some(p) => !p.exists(),
        None => false,
    }
}

/// Persist that the user has completed or skipped the first-run setup prompt.
pub fn mark_setup_completed() {
    let Some(path) = setup_marker_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, "{\"completed\":true}\n");
}

/// Execute the user's chosen setup steps by invoking the running `adobesucks` binary's
/// `install-cli` and/or `install-explorer --all` subcommands.
pub fn run_setup_actions(install_cli: bool, install_explorer: bool) -> Result<Vec<String>, String> {
    let exe = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|e| format!("Could not resolve current executable: {e}"))?;

    let mut summary = Vec::new();

    if install_cli {
        let out = Command::new(&exe)
            .arg("install-cli")
            .output()
            .map_err(|e| format!("Failed to run install-cli: {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(format!("CLI install failed: {err}"));
        }
        summary.push("Installed `adobesucks` CLI onto PATH".into());
    }

    if install_explorer {
        let out = Command::new(&exe)
            .args(["install-explorer", "--all"])
            .output()
            .map_err(|e| format!("Failed to run install-explorer: {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(format!("File explorer integration failed: {err}"));
        }
        summary.push("Enabled file explorer PDF right-click actions".into());
    }

    mark_setup_completed();
    Ok(summary)
}
