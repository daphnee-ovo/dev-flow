// dow/src/core/platform.rs
// Platform detection and XDG path conventions
//
// Related Docs:
// - [CLAUDE.md - dow CLI](../../../CLAUDE.md#dow-cli)

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

pub fn config_dir() -> PathBuf {
    if cfg!(target_os = "windows") {
        let base = env::var("APPDATA").unwrap_or_else(|_| {
            let home = env::var("USERPROFILE").unwrap_or_else(|_| ".".to_string());
            format!("{}\\AppData\\Roaming", home)
        });
        PathBuf::from(base).join("dow")
    } else {
        let base = env::var("XDG_CONFIG_HOME").unwrap_or_else(|_| {
            let home = env::var("HOME").unwrap_or_else(|_| ".".to_string());
            format!("{}/.config", home)
        });
        PathBuf::from(base).join("dow")
    }
}

pub fn data_dir() -> PathBuf {
    if cfg!(target_os = "windows") {
        let base = env::var("LOCALAPPDATA").unwrap_or_else(|_| {
            let home = env::var("USERPROFILE").unwrap_or_else(|_| ".".to_string());
            format!("{}\\AppData\\Local", home)
        });
        PathBuf::from(base).join("dow")
    } else {
        let base = env::var("XDG_DATA_HOME").unwrap_or_else(|_| {
            let home = env::var("HOME").unwrap_or_else(|_| ".".to_string());
            format!("{}/.local/share", home)
        });
        PathBuf::from(base).join("dow")
    }
}

pub fn bundle_dir() -> PathBuf {
    if let Ok(exe) = env::current_exe() {
        if let Some(bundle) = bundle_dir_from_executable(&exe) {
            return bundle;
        }
    }
    data_dir().join("bundle")
}

fn bundle_dir_from_executable(exe: &Path) -> Option<PathBuf> {
    let mut executable_paths = vec![exe.to_path_buf()];
    if let Ok(canonical) = fs::canonicalize(exe) {
        if !executable_paths.iter().any(|path| path == &canonical) {
            executable_paths.push(canonical);
        }
    }

    for executable in executable_paths {
        let Some(exe_dir) = executable.parent() else {
            continue;
        };
        let prefix = exe_dir.parent().unwrap_or(exe_dir);

        // tar.gz structure: ./bin/dow + ./bundle/
        let adjacent = prefix.join("bundle");
        if adjacent.is_dir() {
            return Some(adjacent);
        }

        // Sibling: dow + bundle/ (zip scenario)
        let sibling = exe_dir.join("bundle");
        if sibling.is_dir() {
            return Some(sibling);
        }

        // Homebrew stores formula resources under share/<formula>/.
        let formula_share = prefix.join("share").join("dev-flow").join("bundle");
        if formula_share.is_dir() {
            return Some(formula_share);
        }
    }

    None
}

pub fn agent_plugin_dir(agent: &str) -> Option<PathBuf> {
    let home = env::var("HOME")
        .or_else(|_| env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_string());
    let home = PathBuf::from(home);

    match agent {
        "claude" => Some(home.join(".claude").join("plugins").join("dev-flow")),
        "codex" => Some(home.join(".codex").join("plugins").join("dev-flow")),
        "kiro" => Some(home.join(".kiro").join("skills")),
        "pi" => Some(
            home.join(".pi")
                .join("agent")
                .join("extensions")
                .join("dev-flow"),
        ),
        _ => None,
    }
}

/// Candidate Codex binaries shipped inside the macOS Codex/ChatGPT apps.
///
/// The standalone CLI and the app-integrated runtime expose the same plugin
/// subcommands, but the latter is not necessarily added to the user's PATH.
pub fn codex_cli_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    #[cfg(target_os = "macos")]
    {
        let mut app_roots = vec![PathBuf::from("/Applications")];
        if let Ok(home) = env::var("HOME") {
            app_roots.push(PathBuf::from(home).join("Applications"));
        }

        for root in app_roots {
            for app in ["ChatGPT.app", "Codex.app"] {
                let app_root = root.join(app);
                candidates.push(app_root.join("Contents").join("Resources").join("codex"));
                candidates.push(app_root.join("Contents").join("MacOS").join("codex"));
                candidates.push(app_root.join("Contents").join("MacOS").join("Codex"));
            }
        }
    }

    candidates
}

pub fn codex_personal_marketplace_dir() -> Option<PathBuf> {
    let home = env::var("HOME")
        .or_else(|_| env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_string());
    Some(
        PathBuf::from(home)
            .join(".codex")
            .join("plugins")
            .join(".agents")
            .join("plugins"),
    )
}

pub fn agent_global_instructions(agent: &str) -> Option<PathBuf> {
    let home = env::var("HOME")
        .or_else(|_| env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_string());
    let home = PathBuf::from(home);

    match agent {
        "claude" => Some(home.join(".claude").join("CLAUDE.md")),
        "codex" => Some(home.join(".codex").join("AGENTS.md")),
        "kiro" => Some(home.join(".kiro").join("steering").join("steering.md")),
        "pi" => Some(home.join(".pi").join("agent").join("AGENTS.md")),
        _ => None,
    }
}

pub fn platform_triple() -> &'static str {
    if cfg!(target_os = "linux") && cfg!(target_arch = "x86_64") {
        "linux-x86_64"
    } else if cfg!(target_os = "linux") && cfg!(target_arch = "aarch64") {
        "linux-aarch64"
    } else if cfg!(target_os = "macos") && cfg!(target_arch = "aarch64") {
        "darwin-arm64"
    } else if cfg!(target_os = "macos") && cfg!(target_arch = "x86_64") {
        "darwin-x86_64"
    } else if cfg!(target_os = "windows") && cfg!(target_arch = "x86_64") {
        "windows-x86_64"
    } else {
        "unknown"
    }
}
