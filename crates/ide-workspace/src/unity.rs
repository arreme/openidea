//! Unity project identity. Generated C# solutions are optional, not root markers.

pub(crate) mod assets;
pub mod editor;
pub mod package;

use serde::{Deserialize, Serialize};
use specta::Type;
use std::io::Read;
use std::path::Path;

pub const VERSION_FILE: &str = "ProjectSettings/ProjectVersion.txt";
/// The running Editor's descriptor, written while it has the project open.
pub const EDITOR_INSTANCE_FILE: &str = "Library/EditorInstance.json";
/// Root-relative caches and build outputs, including folders not created yet.
pub const GENERATED_DIRS: &[&str] = &["Library", "Temp", "Obj", "obj", "Logs", "Build", "Builds", "UserSettings"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UnityProjectInfo {
    pub editor_version: Option<String>,
    /// File names relative to the Unity root, in stable order.
    pub solutions: Vec<String>,
    pub projects: Vec<String>,
    pub package: package::UnityPackage,
}

pub fn is_project(root: &Path) -> bool {
    root.join("Assets").is_dir() && root.join(VERSION_FILE).is_file()
}

pub fn detect(root: &Path) -> Option<UnityProjectInfo> {
    if !is_project(root) {
        return None;
    }
    let mut text = String::new();
    let _ = std::fs::File::open(root.join(VERSION_FILE)).and_then(|f| f.take(64 * 1024).read_to_string(&mut text));
    let editor_version = text.lines().find_map(|line| {
        let (key, value) = line.trim_start_matches('\u{feff}').split_once(':')?;
        let value = value.trim();
        (key.trim() == "m_EditorVersion" && !value.is_empty() && value.len() <= 128).then(|| value.to_owned())
    });
    let mut info = UnityProjectInfo {
        editor_version,
        solutions: Vec::new(),
        projects: Vec::new(),
        package: package::status(root),
    };
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            match entry.path().extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
                Some("sln" | "slnx") => info.solutions.push(name),
                Some("csproj") => info.projects.push(name),
                _ => {}
            }
        }
    }
    info.solutions.sort();
    info.projects.sort();
    Some(info)
}

/// The Editor's managed runtime. Unity 7 replaced Mono with CoreCLR; Unity 6 still runs Mono.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum UnityRuntime {
    Mono,
    CoreClr,
}

/// What the Unity attach action needs: the running Editor and the debugger its runtime uses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UnityEditorInfo {
    /// The Editor process, when `Library/EditorInstance.json` says it is running.
    pub pid: Option<u32>,
    pub version: Option<String>,
    pub runtime: UnityRuntime,
    /// The Mono debugger port Unity advertises, when it writes one. Unused for CoreCLR.
    pub debugger_port: Option<u16>,
}

/// Unity 7's editor runtime is CoreCLR; earlier editors run Mono. An unknown version stays on the
/// path that existed before, so an unreadable version never breaks attaching to a Unity 6 Editor.
pub fn runtime_for_version(version: Option<&str>) -> UnityRuntime {
    let major = version
        .and_then(|version| version.split('.').next())
        .and_then(|major| major.parse::<u32>().ok());
    match major {
        Some(major) if major >= 7000 => UnityRuntime::CoreClr,
        _ => UnityRuntime::Mono,
    }
}

/// The running Editor's descriptor and runtime. `None` for a folder that is not a Unity project.
pub fn editor_info(root: &Path) -> Option<UnityEditorInfo> {
    let project = detect(root)?;
    let version = project.editor_version;
    let runtime = runtime_for_version(version.as_deref());
    let (pid, debugger_port) = read_editor_instance(root).unwrap_or((None, None));
    Some(UnityEditorInfo { pid, version, runtime, debugger_port })
}

fn read_editor_instance(root: &Path) -> Option<(Option<u32>, Option<u16>)> {
    let file = std::fs::File::open(root.join(EDITOR_INSTANCE_FILE)).ok()?;
    let value: serde_json::Value = serde_json::from_reader(file.take(64 * 1024)).ok()?;
    let pid = value
        .get("process_id")
        .or_else(|| value.get("pid"))
        .and_then(serde_json::Value::as_u64)
        .and_then(|pid| u32::try_from(pid).ok());
    let port = value
        .get("debugger_port")
        .or_else(|| value.get("debuggerPort"))
        .and_then(serde_json::Value::as_u64)
        .and_then(|port| u16::try_from(port).ok())
        .filter(|port| *port != 0);
    Some((pid, port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_fresh_and_legacy_projects_without_packages_or_solutions() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        std::fs::create_dir(root.join("Assets")).unwrap();
        assert!(detect(root).is_none());
        std::fs::create_dir(root.join("ProjectSettings")).unwrap();
        std::fs::write(
            root.join(VERSION_FILE),
            "\u{feff}m_EditorVersion: 2022.3.62f1\r\nm_EditorVersionWithRevision: ignored\r\n",
        )
        .unwrap();
        let info = detect(root).unwrap();
        assert_eq!(info.editor_version.as_deref(), Some("2022.3.62f1"));
        assert!(info.solutions.is_empty() && info.projects.is_empty());
        std::fs::write(root.join("Game.sln"), "").unwrap();
        std::fs::write(root.join("Game.slnx"), "").unwrap();
        std::fs::write(root.join("Assembly-CSharp.csproj"), "").unwrap();
        std::fs::create_dir(root.join("NotAProject.csproj")).unwrap();
        let info = detect(root).unwrap();
        assert_eq!(info.solutions, ["Game.sln", "Game.slnx"]);
        assert_eq!(info.projects, ["Assembly-CSharp.csproj"]);
        std::fs::write(root.join(VERSION_FILE), "malformed").unwrap();
        assert_eq!(detect(root).unwrap().editor_version, None);
    }

    #[test]
    fn ordinary_csharp_projects_are_not_unity_projects() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("App.csproj"), "").unwrap();
        std::fs::create_dir(temp.path().join("Assets")).unwrap();
        assert!(detect(temp.path()).is_none());
    }

    #[test]
    fn unity_7_editors_run_coreclr_and_older_ones_run_mono() {
        assert_eq!(runtime_for_version(Some("7000.0.0a23")), UnityRuntime::CoreClr);
        assert_eq!(runtime_for_version(Some("7000.0.0")), UnityRuntime::CoreClr);
        assert_eq!(runtime_for_version(Some("6000.7.0f1")), UnityRuntime::Mono);
        assert_eq!(runtime_for_version(Some("2022.3.62f1")), UnityRuntime::Mono);
        assert_eq!(runtime_for_version(Some("not a version")), UnityRuntime::Mono);
        assert_eq!(runtime_for_version(None), UnityRuntime::Mono);
    }

    #[test]
    fn reads_the_running_editor_descriptor() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        std::fs::create_dir(root.join("Assets")).unwrap();
        std::fs::create_dir(root.join("ProjectSettings")).unwrap();
        std::fs::write(root.join(VERSION_FILE), "m_EditorVersion: 7000.0.0a23\n").unwrap();
        std::fs::create_dir_all(root.join("Library")).unwrap();
        std::fs::write(
            root.join(EDITOR_INSTANCE_FILE),
            r#"{"process_id": 4242, "debugger_port": 56042, "version": "7000.0.0a23"}"#,
        )
        .unwrap();

        let info = editor_info(root).unwrap();
        assert_eq!(info.pid, Some(4242));
        assert_eq!(info.debugger_port, Some(56042));
        assert_eq!(info.runtime, UnityRuntime::CoreClr);
        assert_eq!(info.version.as_deref(), Some("7000.0.0a23"));
    }

    #[test]
    fn a_closed_editor_still_reports_the_runtime() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        std::fs::create_dir(root.join("Assets")).unwrap();
        std::fs::create_dir(root.join("ProjectSettings")).unwrap();
        std::fs::write(root.join(VERSION_FILE), "m_EditorVersion: 6000.7.0f1\n").unwrap();

        let info = editor_info(root).unwrap();
        assert_eq!(info.pid, None);
        assert_eq!(info.debugger_port, None);
        assert_eq!(info.runtime, UnityRuntime::Mono);
    }

    #[test]
    fn a_folder_without_a_version_file_has_no_editor_info() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir(temp.path().join("Assets")).unwrap();
        assert!(editor_info(temp.path()).is_none());
    }
}
