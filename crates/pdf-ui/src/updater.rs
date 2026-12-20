//! Automatic background update scanner & self-updater via GitHub Releases.
//!
//! Queries `https://api.github.com/repos/ESAK9781/adobesucks/releases/latest`,
//! compares semantic versions against `CARGO_PKG_VERSION`, and when a newer
//! release with a matching platform archive is published, downloads, extracts,
//! and atomically replaces the running `adobesucks` binary.

use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const GITHUB_REPO: &str = "ESAK9781/adobesucks";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateOutcome {
    UpToDate {
        current: String,
    },
    UpdateAvailable {
        current: String,
        latest: String,
        release_url: String,
        asset_url: Option<String>,
    },
    Updated {
        from: String,
        to: String,
        release_url: String,
    },
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

/// Returns `true` if automatic startup update checks are disabled via environment variable.
pub fn auto_update_disabled() -> bool {
    matches!(
        std::env::var("ADOBESUCKS_DISABLE_AUTO_UPDATE")
            .as_deref()
            .map(str::trim),
        Ok("1" | "true" | "TRUE" | "yes" | "YES")
    )
}

/// Expected GitHub Release archive filename for the current OS & architecture.
pub fn platform_asset_name() -> Option<&'static str> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("adobesucks-macos-arm64.tar.gz")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("adobesucks-macos-x86_64.tar.gz")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("adobesucks-linux-x86_64.tar.gz")
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("adobesucks-windows-x86_64.zip")
    } else {
        None
    }
}

/// Parse a `vMAJOR.MINOR.PATCH` or `MAJOR.MINOR.PATCH` version string.
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major: u64 = parts.next()?.parse().ok()?;
    let minor: u64 = parts.next()?.parse().ok()?;
    let patch: u64 = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

/// Returns `true` if `latest` is strictly newer than `current`.
pub fn is_newer_version(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// Check GitHub Releases for a newer version of `adobesucks`.
/// When `apply` is `true`, automatically downloads and installs the update in place.
pub fn check_and_install_update(apply: bool) -> Result<UpdateOutcome, String> {
    let release = fetch_latest_release()?;
    if release.draft || release.prerelease {
        return Ok(UpdateOutcome::UpToDate {
            current: CURRENT_VERSION.to_string(),
        });
    }

    let latest_clean = release
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();

    if !is_newer_version(&latest_clean, CURRENT_VERSION) {
        return Ok(UpdateOutcome::UpToDate {
            current: CURRENT_VERSION.to_string(),
        });
    }

    let asset_url = platform_asset_name().and_then(|wanted| {
        release
            .assets
            .iter()
            .find(|a| a.name == wanted)
            .map(|a| a.browser_download_url.clone())
    });

    if !apply {
        return Ok(UpdateOutcome::UpdateAvailable {
            current: CURRENT_VERSION.to_string(),
            latest: latest_clean,
            release_url: release.html_url,
            asset_url,
        });
    }

    let Some(download_url) = asset_url else {
        return Ok(UpdateOutcome::UpdateAvailable {
            current: CURRENT_VERSION.to_string(),
            latest: latest_clean,
            release_url: release.html_url,
            asset_url: None,
        });
    };

    if !is_trusted_github_url(&download_url) {
        return Err(format!("Refusing untrusted download URL: {download_url}"));
    }

    install_from_archive_url(&download_url)?;

    Ok(UpdateOutcome::Updated {
        from: CURRENT_VERSION.to_string(),
        to: latest_clean,
        release_url: release.html_url,
    })
}

fn is_trusted_github_url(url: &str) -> bool {
    url.starts_with("https://github.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
}

fn fetch_latest_release() -> Result<GithubRelease, String> {
    let url = format!("https://api.github.com/repos/{GITHUB_REPO}/releases/latest");
    let body = http_get_text(&url)?;
    serde_json::from_str::<GithubRelease>(&body)
        .map_err(|e| format!("Failed to parse GitHub release JSON: {e}"))
}

#[cfg(not(target_os = "windows"))]
fn http_get_text(url: &str) -> Result<String, String> {
    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "12",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            &format!("User-Agent: adobesucks/{CURRENT_VERSION}"),
            url,
        ])
        .output()
        .map_err(|e| format!("Failed to run curl: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("HTTP request failed: {}", stderr.trim()));
    }
    String::from_utf8(output.stdout).map_err(|e| format!("Invalid UTF-8 response: {e}"))
}

#[cfg(target_os = "windows")]
fn http_get_text(url: &str) -> Result<String, String> {
    let script = format!(
        "$ProgressPreference='SilentlyContinue'; \
         (Invoke-WebRequest -UseBasicParsing -TimeoutSec 12 \
         -Headers @{{'Accept'='application/vnd.github+json'; 'User-Agent'='adobesucks/{CURRENT_VERSION}'}} \
         -Uri '{url}').Content"
    );
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .map_err(|e| format!("Failed to run PowerShell: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("HTTP request failed: {}", stderr.trim()));
    }
    String::from_utf8(output.stdout).map_err(|e| format!("Invalid UTF-8 response: {e}"))
}

#[cfg(not(target_os = "windows"))]
fn download_to_file(url: &str, dest: &Path) -> Result<(), String> {
    let dest_str = dest
        .to_str()
        .ok_or_else(|| "Invalid temporary path".to_string())?;
    let status = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "120",
            "-H",
            &format!("User-Agent: adobesucks/{CURRENT_VERSION}"),
            "-o",
            dest_str,
            url,
        ])
        .status()
        .map_err(|e| format!("Failed to run curl download: {e}"))?;
    if !status.success() {
        return Err(format!("Download failed with status {status}"));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn download_to_file(url: &str, dest: &Path) -> Result<(), String> {
    let dest_str = dest
        .to_str()
        .ok_or_else(|| "Invalid temporary path".to_string())?;
    let script = format!(
        "$ProgressPreference='SilentlyContinue'; \
         Invoke-WebRequest -UseBasicParsing -TimeoutSec 120 \
         -Headers @{{'User-Agent'='adobesucks/{CURRENT_VERSION}'}} \
         -Uri '{url}' -OutFile '{dest_str}'"
    );
    let status = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status()
        .map_err(|e| format!("Failed to run PowerShell download: {e}"))?;
    if !status.success() {
        return Err(format!("Download failed with status {status}"));
    }
    Ok(())
}

fn install_from_archive_url(download_url: &str) -> Result<(), String> {
    let current_exe = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|e| format!("Could not resolve current executable: {e}"))?;

    let work_dir = std::env::temp_dir().join(format!(
        "adobesucks_update_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    ));
    let extract_dir = work_dir.join("extracted");
    std::fs::create_dir_all(&extract_dir)
        .map_err(|e| format!("Failed to create temp update dir: {e}"))?;

    let result = (|| -> Result<(), String> {
        let archive_name = if cfg!(target_os = "windows") {
            "release.zip"
        } else {
            "release.tar.gz"
        };
        let archive_path = work_dir.join(archive_name);
        download_to_file(download_url, &archive_path)?;
        extract_archive(&archive_path, &extract_dir)?;

        let bin_name = if cfg!(target_os = "windows") {
            "adobesucks.exe"
        } else {
            "adobesucks"
        };
        let new_bin = find_binary_in_dir(&extract_dir, bin_name)
            .ok_or_else(|| format!("Updated binary `{bin_name}` not found in release archive"))?;

        let meta = std::fs::metadata(&new_bin)
            .map_err(|e| format!("Failed to stat downloaded binary: {e}"))?;
        if meta.len() < 1024 {
            return Err("Downloaded binary is unexpectedly small; aborting update".into());
        }

        replace_executable(&current_exe, &new_bin)
    })();

    let _ = std::fs::remove_dir_all(&work_dir);
    result
}

#[cfg(not(target_os = "windows"))]
fn extract_archive(archive: &Path, dest: &Path) -> Result<(), String> {
    let status = Command::new("tar")
        .arg("-xzf")
        .arg(archive)
        .arg("-C")
        .arg(dest)
        .status()
        .map_err(|e| format!("Failed to run tar: {e}"))?;
    if !status.success() {
        return Err(format!("tar extraction failed with status {status}"));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn extract_archive(archive: &Path, dest: &Path) -> Result<(), String> {
    let a = archive.to_str().ok_or("Invalid archive path")?;
    let d = dest.to_str().ok_or("Invalid extract path")?;
    let script = format!(
        "$ProgressPreference='SilentlyContinue'; \
         Expand-Archive -Force -Path '{a}' -DestinationPath '{d}'"
    );
    let status = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status()
        .map_err(|e| format!("Failed to run Expand-Archive: {e}"))?;
    if !status.success() {
        return Err(format!("Zip extraction failed with status {status}"));
    }
    Ok(())
}

fn find_binary_in_dir(dir: &Path, bin_name: &str) -> Option<PathBuf> {
    let direct = dir.join(bin_name);
    if direct.is_file() {
        return Some(direct);
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir()
            && let Some(found) = find_binary_in_dir(&path, bin_name)
        {
            return Some(found);
        }
    }
    None
}

fn replace_executable(current_exe: &Path, new_bin: &Path) -> Result<(), String> {
    let parent = current_exe
        .parent()
        .ok_or_else(|| "Current executable has no parent directory".to_string())?;
    let staged = parent.join(format!(".adobesucks_new_{}", std::process::id()));

    std::fs::copy(new_bin, &staged)
        .map_err(|e| format!("Failed to stage updated binary in {}: {e}", parent.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755));
        if let Err(e) = std::fs::rename(&staged, current_exe) {
            let _ = std::fs::remove_file(&staged);
            return Err(format!("Failed to replace executable: {e}"));
        }
    }

    #[cfg(target_os = "windows")]
    {
        let backup = current_exe.with_extension("exe.old");
        let _ = std::fs::remove_file(&backup);
        std::fs::rename(current_exe, &backup)
            .map_err(|e| format!("Failed to move running executable aside: {e}"))?;
        if let Err(e) = std::fs::rename(&staged, current_exe) {
            let _ = std::fs::rename(&backup, current_exe);
            let _ = std::fs::remove_file(&staged);
            return Err(format!("Failed to install updated executable: {e}"));
        }
    }

    // If running inside a macOS .app bundle, refresh the ad-hoc signature so Gatekeeper stays happy.
    #[cfg(target_os = "macos")]
    {
        if let Some(app_bundle) = find_enclosing_app_bundle(current_exe) {
            let _ = Command::new("codesign")
                .args(["--force", "--deep", "--sign", "-"])
                .arg(&app_bundle)
                .status();
        }
    }

    Ok(())
}

#[cfg(target_os = "macos")]
fn find_enclosing_app_bundle(exe: &Path) -> Option<PathBuf> {
    for ancestor in exe.ancestors() {
        if ancestor
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
        {
            return Some(ancestor.to_path_buf());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parsing_and_comparison() {
        assert_eq!(parse_semver("v0.2.0"), Some((0, 2, 0)));
        assert_eq!(parse_semver("1.4.12-beta.1"), Some((1, 4, 12)));
        assert_eq!(parse_semver("2.1"), Some((2, 1, 0)));
        assert_eq!(parse_semver("invalid"), None);

        assert!(is_newer_version("v0.2.0", "0.1.0"));
        assert!(is_newer_version("1.0.0", "0.9.9"));
        assert!(!is_newer_version("v0.1.0", "0.1.0"));
        assert!(!is_newer_version("0.0.9", "0.1.0"));
    }

    #[test]
    fn trusted_url_validation() {
        assert!(is_trusted_github_url(
            "https://github.com/ESAK9781/adobesucks/releases/download/v0.2.0/adobesucks-macos-arm64.tar.gz"
        ));
        assert!(is_trusted_github_url(
            "https://objects.githubusercontent.com/github-production-release-asset/123"
        ));
        assert!(!is_trusted_github_url("http://github.com/ESAK9781/adobesucks"));
        assert!(!is_trusted_github_url("https://evil.example.com/adobesucks.tar.gz"));
    }
}
