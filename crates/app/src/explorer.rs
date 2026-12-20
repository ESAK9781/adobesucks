//! System file explorer context-menu / Quick Action integration for PDF files.
//!
//! Supports:
//! - **macOS**: Finder Quick Actions (`~/Library/Services/*.workflow`)
//! - **Windows**: File Explorer context menu (`HKCU\Software\Classes\SystemFileAssociations\.pdf\shell\adobesucks_*`)
//! - **Linux**: KDE Dolphin service menus (`~/.local/share/kio/servicemenus/`) & GNOME Nautilus scripts (`~/.local/share/nautilus/scripts/`)

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Default)]
pub struct ExplorerOptions {
    pub open: bool,
    pub merge: bool,
    pub nuke: bool,
    pub unlock: bool,
}

impl ExplorerOptions {
    pub fn all() -> Self {
        Self {
            open: true,
            merge: true,
            nuke: true,
            unlock: true,
        }
    }
}

struct ActionSpec {
    #[allow(dead_code)]
    id: &'static str,
    title: &'static str,
    /// CLI subcommand args placed before the selected PDF paths (empty = open in GUI).
    cli_args: &'static [&'static str],
    enabled: bool,
}

fn action_specs(opts: &ExplorerOptions) -> Vec<ActionSpec> {
    vec![
        ActionSpec {
            id: "open",
            title: "Open with adobesucks",
            cli_args: &[],
            enabled: opts.open,
        },
        ActionSpec {
            id: "merge",
            title: "Merge PDFs with adobesucks",
            cli_args: &["merge"],
            enabled: opts.merge,
        },
        ActionSpec {
            id: "nuke",
            title: "Nuke PDF with adobesucks",
            cli_args: &["nuke"],
            enabled: opts.nuke,
        },
        ActionSpec {
            id: "unlock",
            title: "Remove Locks with adobesucks",
            cli_args: &["strip"],
            enabled: opts.unlock,
        },
    ]
}

/// Resolve the preferred `adobesucks` executable path for context-menu invocations.
fn resolve_executable() -> Result<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let app_bin = PathBuf::from("/Applications/adobesucks.app/Contents/MacOS/adobesucks");
        if app_bin.is_file() {
            return Ok(app_bin);
        }
    }
    let exe = std::env::current_exe().context("Could not determine current executable path")?;
    Ok(std::fs::canonicalize(&exe).unwrap_or(exe))
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Install selected file-explorer context menu options for PDF files.
/// Returns a list of human-readable installed items.
pub fn install_explorer_actions(
    opts: &ExplorerOptions,
    services_dir_override: Option<&Path>,
) -> Result<Vec<String>> {
    let exe = resolve_executable()?;
    let specs = action_specs(opts);

    #[cfg(target_os = "macos")]
    {
        install_macos(&exe, &specs, services_dir_override)
    }
    #[cfg(target_os = "windows")]
    {
        let _ = services_dir_override;
        install_windows(&exe, &specs)
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        install_linux(&exe, &specs, services_dir_override)
    }
}

/// Remove all `adobesucks` file-explorer context menu options.
pub fn uninstall_explorer_actions(services_dir_override: Option<&Path>) -> Result<Vec<String>> {
    let specs = action_specs(&ExplorerOptions::all());

    #[cfg(target_os = "macos")]
    {
        uninstall_macos(&specs, services_dir_override)
    }
    #[cfg(target_os = "windows")]
    {
        let _ = services_dir_override;
        uninstall_windows(&specs)
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        uninstall_linux(&specs, services_dir_override)
    }
}

// ---------------------------------------------------------------------------
// macOS Finder Quick Actions (~/Library/Services/*.workflow)
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
fn macos_services_dir(override_dir: Option<&Path>) -> Result<PathBuf> {
    if let Some(dir) = override_dir {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("Failed to create {}", dir.display()))?;
        return Ok(dir.to_path_buf());
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("HOME environment variable is not set"))?;
    let dir = home.join("Library/Services");
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("Failed to create {}", dir.display()))?;
    Ok(dir)
}

#[cfg(target_os = "macos")]
fn build_macos_shell_script(exe: &Path, spec: &ActionSpec) -> String {
    let bin = shell_quote(&exe.to_string_lossy());
    if spec.cli_args.is_empty() {
        // Launch GUI (detached so Finder Quick Action completes cleanly)
        format!("nohup {bin} \"$@\" >/dev/null 2>&1 &")
    } else {
        let args = spec
            .cli_args
            .iter()
            .map(|a| shell_quote(a))
            .collect::<Vec<_>>()
            .join(" ");
        format!(
            "set -e\nOUT=$({bin} {args} \"$@\" 2>&1) || {{ osascript -e \"display notification \\\"Action failed\\\" with title \\\"adobesucks\\\"\"; exit 1; }}\nosascript -e 'display notification \"Completed successfully\" with title \"adobesucks\"'\n"
        )
    }
}

#[cfg(target_os = "macos")]
fn write_macos_workflow(services_dir: &Path, exe: &Path, spec: &ActionSpec) -> Result<PathBuf> {
    let bundle = services_dir.join(format!("{}.workflow", spec.title));
    let contents = bundle.join("Contents");
    std::fs::create_dir_all(&contents)
        .with_context(|| format!("Failed to create {}", contents.display()))?;

    let info_plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>NSServices</key>
	<array>
		<dict>
			<key>NSBackgroundColorName</key>
			<string>background</string>
			<key>NSIconName</key>
			<string>NSActionTemplate</string>
			<key>NSMenuItem</key>
			<dict>
				<key>default</key>
				<string>{title}</string>
			</dict>
			<key>NSMessage</key>
			<string>runWorkflowAsService</string>
			<key>NSRequiredContext</key>
			<dict>
				<key>NSApplicationIdentifier</key>
				<string>com.apple.finder</string>
			</dict>
			<key>NSSendFileTypes</key>
			<array>
				<string>com.adobe.pdf</string>
			</array>
		</dict>
	</array>
</dict>
</plist>
"#,
        title = xml_escape(spec.title)
    );

    let script = build_macos_shell_script(exe, spec);
    let document_wflow = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>AMApplicationBuild</key>
	<string>523</string>
	<key>AMApplicationVersion</key>
	<string>2.10</string>
	<key>AMDocumentVersion</key>
	<string>2</string>
	<key>actions</key>
	<array>
		<dict>
			<key>action</key>
			<dict>
				<key>AMAccepts</key>
				<dict>
					<key>Container</key>
					<string>List</string>
					<key>Optional</key>
					<true/>
					<key>Types</key>
					<array>
						<string>com.apple.cocoa.path</string>
					</array>
				</dict>
				<key>AMActionVersion</key>
				<string>2.0.3</string>
				<key>AMApplication</key>
				<array>
					<string>Automator</string>
				</array>
				<key>AMCategory</key>
				<string>AMCategoryUtilities</string>
				<key>AMIconName</key>
				<string>Run Shell Script</string>
				<key>AMName</key>
				<string>Run Shell Script</string>
				<key>AMProvides</key>
				<dict>
					<key>Container</key>
					<string>List</string>
					<key>Types</key>
					<array>
						<string>com.apple.cocoa.path</string>
					</array>
				</dict>
				<key>ActionBundlePath</key>
				<string>/System/Library/Automator/Run Shell Script.action</string>
				<key>ActionName</key>
				<string>Run Shell Script</string>
				<key>ActionParameters</key>
				<dict>
					<key>COMMAND_STRING</key>
					<string>{script}</string>
					<key>CheckedForUserDefaultShell</key>
					<true/>
					<key>inputMethod</key>
					<integer>1</integer>
					<key>shell</key>
					<string>/bin/zsh</string>
					<key>source</key>
					<string></string>
				</dict>
				<key>BundleIdentifier</key>
				<string>com.apple.RunShellScript</string>
				<key>CFBundleVersion</key>
				<string>2.0.3</string>
				<key>CanShowSelectedItemsWhenRun</key>
				<false/>
				<key>CanShowWhenRun</key>
				<true/>
				<key>Category</key>
				<array>
					<string>AMCategoryUtilities</string>
				</array>
				<key>Class Name</key>
				<string>RunShellScriptAction</string>
				<key>InputUUID</key>
				<string>A1B2C3D4-0001-4000-8000-000000000001</string>
				<key>OutputUUID</key>
				<string>A1B2C3D4-0001-4000-8000-000000000002</string>
				<key>UUID</key>
				<string>A1B2C3D4-0001-4000-8000-000000000003</string>
			</dict>
		</dict>
	</array>
	<key>connectors</key>
	<dict/>
	<key>workflowMetaData</key>
	<dict>
		<key>applicationBundleID</key>
		<string>com.apple.finder</string>
		<key>applicationBundleIDsByPath</key>
		<dict>
			<key>/System/Library/CoreServices/Finder.app</key>
			<string>com.apple.finder</string>
		</dict>
		<key>applicationPath</key>
		<string>/System/Library/CoreServices/Finder.app</string>
		<key>applicationPaths</key>
		<array>
			<string>/System/Library/CoreServices/Finder.app</string>
		</array>
		<key>inputTypeIdentifier</key>
		<string>com.apple.Automator.fileSystemObject.PDF</string>
		<key>outputTypeIdentifier</key>
		<string>com.apple.Automator.nothing</string>
		<key>presentationMode</key>
		<integer>15</integer>
		<key>processesInput</key>
		<false/>
		<key>serviceApplicationBundleID</key>
		<string>com.apple.finder</string>
		<key>serviceApplicationPath</key>
		<string>/System/Library/CoreServices/Finder.app</string>
		<key>serviceInputTypeIdentifier</key>
		<string>com.apple.Automator.fileSystemObject.PDF</string>
		<key>serviceOutputTypeIdentifier</key>
		<string>com.apple.Automator.nothing</string>
		<key>serviceProcessesInput</key>
		<false/>
		<key>systemImageName</key>
		<string>NSActionTemplate</string>
		<key>useAutomaticInputType</key>
		<false/>
		<key>workflowTypeIdentifier</key>
		<string>com.apple.Automator.servicesMenu</string>
	</dict>
</dict>
</plist>
"#,
        script = xml_escape(&script)
    );

    std::fs::write(contents.join("Info.plist"), info_plist)?;
    std::fs::write(contents.join("document.wflow"), document_wflow)?;
    Ok(bundle)
}

#[cfg(target_os = "macos")]
fn install_macos(
    exe: &Path,
    specs: &[ActionSpec],
    override_dir: Option<&Path>,
) -> Result<Vec<String>> {
    let services_dir = macos_services_dir(override_dir)?;
    let mut installed = Vec::new();
    for spec in specs {
        let bundle = services_dir.join(format!("{}.workflow", spec.title));
        if spec.enabled {
            write_macos_workflow(&services_dir, exe, spec)?;
            installed.push(format!("{} -> {}", spec.title, bundle.display()));
        } else if bundle.exists() {
            let _ = std::fs::remove_dir_all(&bundle);
        }
    }
    if override_dir.is_none() {
        let _ = std::process::Command::new("/System/Library/CoreServices/pbs")
            .arg("-flush")
            .status();
    }
    Ok(installed)
}

#[cfg(target_os = "macos")]
fn uninstall_macos(specs: &[ActionSpec], override_dir: Option<&Path>) -> Result<Vec<String>> {
    let services_dir = macos_services_dir(override_dir)?;
    let mut removed = Vec::new();
    for spec in specs {
        let bundle = services_dir.join(format!("{}.workflow", spec.title));
        if bundle.exists() {
            std::fs::remove_dir_all(&bundle)
                .with_context(|| format!("Failed to remove {}", bundle.display()))?;
            removed.push(bundle.display().to_string());
        }
    }
    if override_dir.is_none() {
        let _ = std::process::Command::new("/System/Library/CoreServices/pbs")
            .arg("-flush")
            .status();
    }
    Ok(removed)
}

// ---------------------------------------------------------------------------
// Windows File Explorer context menu (HKCU, no admin required)
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
fn install_windows(exe: &Path, specs: &[ActionSpec]) -> Result<Vec<String>> {
    let exe_str = exe.to_string_lossy();
    let mut installed = Vec::new();
    for spec in specs {
        let base_key = format!(
            r"HKCU\Software\Classes\SystemFileAssociations\.pdf\shell\adobesucks_{}",
            spec.id
        );
        if !spec.enabled {
            let _ = std::process::Command::new("reg")
                .args(["delete", &base_key, "/f"])
                .status();
            continue;
        }
        let cmd_key = format!(r"{base_key}\command");
        let cmd_val = if spec.cli_args.is_empty() {
            format!("\"{exe_str}\" \"%1\"")
        } else {
            format!("\"{exe_str}\" {} \"%1\"", spec.cli_args.join(" "))
        };
        let status1 = std::process::Command::new("reg")
            .args(["add", &base_key, "/ve", "/d", spec.title, "/f"])
            .status()
            .context("Failed to run reg.exe")?;
        let status2 = std::process::Command::new("reg")
            .args(["add", &cmd_key, "/ve", "/d", &cmd_val, "/f"])
            .status()
            .context("Failed to run reg.exe")?;
        if !status1.success() || !status2.success() {
            anyhow::bail!("reg.exe failed while registering {}", spec.title);
        }
        installed.push(format!("{} ({base_key})", spec.title));
    }
    Ok(installed)
}

#[cfg(target_os = "windows")]
fn uninstall_windows(specs: &[ActionSpec]) -> Result<Vec<String>> {
    let mut removed = Vec::new();
    for spec in specs {
        let base_key = format!(
            r"HKCU\Software\Classes\SystemFileAssociations\.pdf\shell\adobesucks_{}",
            spec.id
        );
        let status = std::process::Command::new("reg")
            .args(["delete", &base_key, "/f"])
            .status();
        if status.is_ok_and(|s| s.success()) {
            removed.push(base_key);
        }
    }
    Ok(removed)
}

// ---------------------------------------------------------------------------
// Linux (KDE Dolphin service menu + GNOME Nautilus scripts)
// ---------------------------------------------------------------------------

#[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
fn install_linux(
    exe: &Path,
    specs: &[ActionSpec],
    override_dir: Option<&Path>,
) -> Result<Vec<String>> {
    use std::os::unix::fs::PermissionsExt;

    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("HOME environment variable is not set"))?;
    let kio_dir = override_dir
        .map(|d| d.join("kio/servicemenus"))
        .unwrap_or_else(|| home.join(".local/share/kio/servicemenus"));
    let nautilus_dir = override_dir
        .map(|d| d.join("nautilus/scripts"))
        .unwrap_or_else(|| home.join(".local/share/nautilus/scripts"));
    std::fs::create_dir_all(&kio_dir)?;
    std::fs::create_dir_all(&nautilus_dir)?;

    let bin = shell_quote(&exe.to_string_lossy());
    let mut installed = Vec::new();
    let mut kio_actions = Vec::new();
    let mut kio_body = String::new();

    for spec in specs {
        let nautilus_script = nautilus_dir.join(spec.title);
        if !spec.enabled {
            let _ = std::fs::remove_file(&nautilus_script);
            continue;
        }
        let args = if spec.cli_args.is_empty() {
            String::new()
        } else {
            format!("{} ", spec.cli_args.join(" "))
        };
        let script_body = format!("#!/usr/bin/env sh\nexec {bin} {args}\"$@\"\n");
        std::fs::write(&nautilus_script, script_body)?;
        std::fs::set_permissions(&nautilus_script, std::fs::Permissions::from_mode(0o755))?;
        installed.push(format!("{} -> {}", spec.title, nautilus_script.display()));

        let act_id = format!("adobesucks_{}", spec.id);
        kio_actions.push(act_id.clone());
        kio_body.push_str(&format!(
            "\n[Desktop Action {act_id}]\nName={}\nIcon=application-pdf\nExec={bin} {args}%F\n",
            spec.title
        ));
    }

    let desktop_path = kio_dir.join("adobesucks.desktop");
    if kio_actions.is_empty() {
        let _ = std::fs::remove_file(&desktop_path);
    } else {
        let header = format!(
            "[Desktop Entry]\nType=Service\nMimeType=application/pdf;\nActions={};\nX-KDE-Submenu=adobesucks\n",
            kio_actions.join(";")
        );
        std::fs::write(&desktop_path, format!("{header}{kio_body}"))?;
        installed.push(format!("KDE Dolphin menu -> {}", desktop_path.display()));
    }

    Ok(installed)
}

#[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
fn uninstall_linux(specs: &[ActionSpec], override_dir: Option<&Path>) -> Result<Vec<String>> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("HOME environment variable is not set"))?;
    let kio_path = override_dir
        .map(|d| d.join("kio/servicemenus/adobesucks.desktop"))
        .unwrap_or_else(|| home.join(".local/share/kio/servicemenus/adobesucks.desktop"));
    let nautilus_dir = override_dir
        .map(|d| d.join("nautilus/scripts"))
        .unwrap_or_else(|| home.join(".local/share/nautilus/scripts"));

    let mut removed = Vec::new();
    if kio_path.exists() {
        std::fs::remove_file(&kio_path)?;
        removed.push(kio_path.display().to_string());
    }
    for spec in specs {
        let p = nautilus_dir.join(spec.title);
        if p.exists() {
            std::fs::remove_file(&p)?;
            removed.push(p.display().to_string());
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_and_shell_escaping() {
        assert_eq!(xml_escape("a & b <c>"), "a &amp; b &lt;c&gt;");
        assert_eq!(shell_quote("/tmp/a'b/adobesucks"), "'/tmp/a'\\''b/adobesucks'");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_workflow_install_and_uninstall_roundtrip() {
        let tmp = std::env::temp_dir().join(format!(
            "adobesucks_explorer_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        let opts = ExplorerOptions::all();
        let installed = install_explorer_actions(&opts, Some(&tmp)).unwrap();
        assert_eq!(installed.len(), 4);
        assert!(tmp.join("Merge PDFs with adobesucks.workflow/Contents/Info.plist").is_file());
        assert!(tmp.join("Nuke PDF with adobesucks.workflow/Contents/document.wflow").is_file());
        assert!(tmp.join("Remove Locks with adobesucks.workflow/Contents/document.wflow").is_file());
        assert!(tmp.join("Open with adobesucks.workflow/Contents/document.wflow").is_file());

        let removed = uninstall_explorer_actions(Some(&tmp)).unwrap();
        assert_eq!(removed.len(), 4);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
