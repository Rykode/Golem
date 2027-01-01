use crate::godot_versions;
use crate::models::*;
use crate::projects;
use std::fs;
use std::path::{Path, PathBuf};
use crate::AppHandle;

const SKIP_DIRS: [&str; 6] = [".git", ".import", ".godot", ".godothub", "Addons", "addons"];

fn walk<F: FnMut(&Path)>(dir: &Path, depth: usize, max_depth: usize, visit: &mut F) {
    if depth > max_depth {
        return;
    }
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let is_dir = match entry.file_type() {
            Ok(ft) => ft.is_dir(),
            Err(_) => entry.path().is_dir(),
        };
        let path = entry.path();
        if is_dir {
            let name = entry.file_name().to_string_lossy().to_string();
            if SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            visit(&path);
            walk(&path, depth + 1, max_depth, visit);
        } else {
            visit(&path);
        }
    }
}

fn collect_matching_paths<F>(dirs: &[String], max_depth: usize, mut matcher: F) -> Vec<PathBuf>
where
    F: FnMut(&Path) -> bool,
{
    let mut results = Vec::new();
    for dir in dirs {
        let root = PathBuf::from(dir);
        if !root.exists() {
            continue;
        }
        walk(&root, 0, max_depth, &mut |path| {
            if matcher(path) {
                results.push(path.to_path_buf());
            }
        });
    }
    results
}
fn register_version_candidate(
    app: &AppHandle,
    candidate: PathBuf,
    existing: &mut Vec<InstalledGodotVersion>,
    existing_paths: &[String],
) -> Result<Option<InstalledGodotVersion>, String> {
    let exe_path = if candidate.is_dir() {
        match resolve_macos_bundle_exe(&candidate) {
            Some(p) => p,
            None => return Ok(None),
        }
    } else {
        candidate
    };

    let exe_str = exe_path.to_string_lossy().to_string();

    if existing_paths.contains(&exe_str) {
        return Ok(None);
    }

    let raw_version = probe_version(&exe_path);

    // Without a version in the output or the file name this is not a Godot build we can tell apart.
    let base_tag = if raw_version.is_empty() {
        let fname = exe_path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        match godot_versions::parse_godot_tag_from_filename(fname) {
            Some(tag) => tag,
            None => return Ok(None),
        }
    } else {
        normalize_tag(&raw_version)
    };

    let is_mono = is_mono_build(&exe_path);
    let mut tag = if is_mono && !base_tag.ends_with("-mono") {
        format!("{}-mono", base_tag)
    } else {
        base_tag
    };

    let mut custom_name = None;
    if existing
        .iter()
        .any(|v| v.tag == tag && v.is_mono == is_mono && Path::new(&v.executable_path).exists())
    {
        // A second official build of a version adds nothing. A custom one is its own build unless it
        // is a copy of one already listed.
        let official = raw_version.is_empty() || raw_version.split('.').any(|part| part == "official");
        if official
            || existing
                .iter()
                .any(|v| v.version == raw_version && same_contents(Path::new(&v.executable_path), &exe_path))
        {
            return Ok(None);
        }
        let mut name = exe_path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        if existing.iter().any(|v| v.custom_name.as_deref() == Some(name.as_str())) {
            if let Some(folder) = exe_path.parent().and_then(Path::file_name) {
                name = format!("{name} ({})", folder.to_string_lossy());
            }
        }
        let taken: Vec<String> = existing.iter().map(|v| v.tag.clone()).collect();
        tag = unique_custom_tag(&name, is_mono, &taken);
        custom_name = Some(name);
    }

    let version = if raw_version.is_empty() {
        let v = tag.trim_end_matches("-mono");
        v.split('-')
            .next()
            .unwrap_or(v)
            .trim_start_matches('v')
            .to_string()
    } else {
        raw_version
    };

    let installed = InstalledGodotVersion {
        tag,
        version,
        executable_path: exe_str,
        is_mono,
        installed_at: chrono::Utc::now().to_rfc3339(),
        managed_by: custom_name.is_some().then(|| godot_versions::CUSTOM_BUILD.to_string()),
        custom_name,
        install_root: None,
        supports_console: false,
    };

    match godot_versions::register_version(app, installed.clone()) {
        Ok(true) => {
            existing.push(installed.clone());
            projects::rebind_projects_to_version(app, &installed);
            Ok(Some(installed))
        }
        Ok(false) => Ok(None),
        Err(e) => Err(e),
    }
}

pub async fn scan_for_projects(
    app: AppHandle,
    dirs: Vec<String>,
    depth: u32,
) -> Result<Vec<Project>, String> {
    tokio::task::spawn_blocking(move || {
        let result = scan_for_projects_blocking(app.clone(), dirs, depth, false)?;
        Ok(result.added)
    })
    .await
    .map_err(|e| e.to_string())?
}

pub async fn scan_for_projects_with_info(
    app: AppHandle,
    dirs: Vec<String>,
    depth: u32,
) -> Result<ScanProjectsResult, String> {
    tokio::task::spawn_blocking(move || scan_for_projects_blocking(app, dirs, depth, true))
        .await
        .map_err(|e| e.to_string())?
}

pub fn scan_for_projects_blocking(
    app: AppHandle,
    dirs: Vec<String>,
    depth: u32,
    include_dismissed: bool,
) -> Result<ScanProjectsResult, String> {
    let existing = projects::list_projects_blocking(&app);
    let existing_paths: Vec<String> = existing.iter().map(|p| p.path.clone()).collect();
    let max_depth = depth as usize;

    let dismissed = crate::settings::read_settings(&app).dismissed_project_paths;

    let found_dirs = collect_matching_paths(&dirs, max_depth, |path| {
        path.is_file()
            && path
                .file_name()
                .map(|n| n == "project.godot")
                .unwrap_or(false)
    });

    let mut found_dismissed: Vec<String> = vec![];

    let new_dirs: Vec<PathBuf> = found_dirs
        .into_iter()
        .filter(|d| {
            let parent_path = d
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            if projects::contains_path(&existing_paths, &parent_path) {
                return false;
            }
            if projects::contains_path(&dismissed, &parent_path) {
                if include_dismissed {
                    found_dismissed.push(parent_path);
                }
                return false;
            }
            true
        })
        .collect();

    let mut taken: std::collections::HashSet<crate::repo_identity::RepoIdentity> = existing
        .iter()
        .filter_map(|p| crate::repo_identity::identity(Path::new(&p.path)))
        .collect();
    let mut candidates: Vec<(PathBuf, Option<crate::repo_identity::RepoLocation>)> = new_dirs
        .into_iter()
        .filter_map(|p| p.parent().map(|pp| pp.to_path_buf()))
        .map(|dir| {
            let location = crate::repo_identity::locate(&dir);
            (dir, location)
        })
        .collect();
    candidates.sort_by_key(|(_, location)| {
        !location.as_ref().is_some_and(|l| l.is_main_worktree)
    });
    let project_dirs: Vec<PathBuf> = candidates
        .into_iter()
        .filter(|(_, location)| match location {
            Some(l) => taken.insert(l.identity.clone()),
            None => true,
        })
        .map(|(dir, _)| dir)
        .collect();

    let total = project_dirs.len();
    let _ = app.emit("project-scan-progress", (0usize, total));

    let added = register_found(
        project_dirs,
        |dir| projects::register_project(app.clone(), dir.to_string_lossy().to_string(), String::new(), None).ok(),
        |done| {
            let _ = app.emit("project-scan-progress", (done, total));
        },
    );
    if !added.is_empty() {
        let _ = app.emit("watcher:project-scan-done", ());
    }
    Ok(ScanProjectsResult {
        added,
        found_dismissed,
    })
}

/// Whether two files hold the same bytes. An unreadable file matches nothing.
fn same_contents(a: &Path, b: &Path) -> bool {
    use std::io::{BufRead, BufReader};
    let (Ok(a), Ok(b)) = (fs::File::open(a), fs::File::open(b)) else {
        return false;
    };
    let length = |file: &fs::File| file.metadata().map(|m| m.len()).ok();
    if length(&a) != length(&b) {
        return false;
    }
    let mut a = BufReader::with_capacity(1 << 16, a);
    let mut b = BufReader::with_capacity(1 << 16, b);
    loop {
        let (Ok(left), Ok(right)) = (a.fill_buf(), b.fill_buf()) else {
            return false;
        };
        if left.is_empty() || right.is_empty() {
            return left.is_empty() && right.is_empty();
        }
        let read = left.len().min(right.len());
        if left[..read] != right[..read] {
            return false;
        }
        a.consume(read);
        b.consume(read);
    }
}

/// Mono is read from the executable's own name or its folder, never from the whole path
/// (`C:\\Users\\monolith\\...` is not a mono build).
fn is_mono_build(exe: &Path) -> bool {
    let has_mono = |name: Option<&std::ffi::OsStr>| name.is_some_and(|n| n.to_string_lossy().to_lowercase().contains("mono"));
    if has_mono(exe.file_name()) {
        return true;
    }
    if exe.parent().is_some_and(|parent| has_mono(parent.file_name())) {
        return true;
    }
    exe.ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .is_some_and(|bundle| has_mono(bundle.file_name()))
}

/// Installers, this app and its launcher also have "godot" in their name.
fn is_installer_or_self(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
    if ["setup", "install", "uninstall", "unins", "godothub", "golem", "update"].iter().any(|word| name.contains(word)) {
        return true;
    }
    std::env::current_exe().is_ok_and(|own| own == path)
}

fn looks_like_executable(path: &Path) -> bool {
    if is_installer_or_self(path) {
        return false;
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_lowercase();
    // A self-built engine keeps its export templates beside the editor, and they report the same version.
    if name.contains(".template_") {
        return false;
    }

    #[cfg(target_os = "macos")]
    {
        return path.is_dir() && name.ends_with(".app") && name.contains("godot");
    }

    #[cfg(target_os = "windows")]
    {
        path.is_file()
            && name.ends_with(".exe")
            && name.contains("godot")
            && !name.contains("console")
    }

    #[cfg(target_os = "linux")]
    {
        if !path.is_file() || !name.starts_with("godot") {
            return false;
        }
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
}

fn resolve_macos_bundle_exe(app_bundle: &Path) -> Option<PathBuf> {
    let macos_dir = app_bundle.join("Contents/MacOS");
    let entries = fs::read_dir(&macos_dir).ok()?;
    entries.flatten().map(|e| e.path()).find(|p| p.is_file())
}

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
use crate::terminal::CREATE_NO_WINDOW;

fn extract_version_line(raw: &str) -> Option<&str> {
    fn numeric(part: Option<&str>) -> bool {
        part.is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
    }
    raw.lines().map(str::trim).find(|line| {
        let mut parts = line.split('.');
        numeric(parts.next()) && numeric(parts.next())
    })
}

/// A large build can take several seconds to start the first time.
const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Reads a child's pipe while it runs. Some builds do not exit until their output has been read.
fn drain(pipe: Option<impl std::io::Read + Send + 'static>) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            // Only the start is kept; the rest is still read so the child is not left waiting.
            use std::io::Read;
            let _ = pipe.by_ref().take(1024 * 1024).read_to_end(&mut bytes);
            let _ = std::io::copy(&mut pipe, &mut std::io::sink());
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

fn probe_version(exe: &Path) -> String {
    let mut cmd = std::process::Command::new(exe);
    crate::terminal::sanitize_child_env(&mut cmd);
    cmd.arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let Ok(mut child) = cmd.spawn() else {
        return String::new();
    };
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    // Whatever this file is, it must not hang the scan: kill it when it does not answer.
    let deadline = std::time::Instant::now() + PROBE_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(25)),
            _ => {
                // A launcher shim can leave the real editor holding the pipes, so kill the whole tree and
                // do not wait for the output.
                #[cfg(target_os = "windows")]
                {
                    let mut kill = std::process::Command::new("taskkill");
                    kill.args(["/PID", &child.id().to_string(), "/T", "/F"]).creation_flags(CREATE_NO_WINDOW);
                    let _ = kill.output();
                }
                let _ = child.kill();
                let _ = child.wait();
                return String::new();
            }
        }
    }
    let stdout = stdout.join().unwrap_or_default();
    let stderr = stderr.join().unwrap_or_default();
    extract_version_line(&stdout)
        .or_else(|| extract_version_line(&stderr))
        .unwrap_or_default()
        .to_string()
}

fn normalize_tag(raw: &str) -> String {
    let parts: Vec<&str> = raw.trim().split('.').filter(|p| !p.is_empty()).collect();
    let mut numeric = vec![];
    let mut i = 0;
    while i < parts.len() && !parts[i].is_empty() && parts[i].chars().all(|c| c.is_ascii_digit()) {
        numeric.push(parts[i]);
        i += 1;
    }
    if numeric.is_empty() {
        return raw.trim().to_string();
    }
    let channel = parts.get(i).copied().unwrap_or("stable");
    format!("{}-{}", numeric.join("."), channel)
}

pub async fn scan_for_versions(
    app: AppHandle,
    dirs: Vec<String>,
    depth: u32,
) -> Result<Vec<InstalledGodotVersion>, String> {
    tokio::task::spawn_blocking(move || scan_for_versions_blocking(app, dirs, depth))
        .await
        .map_err(|e| e.to_string())?
}

pub fn scan_for_versions_blocking(
    app: AppHandle,
    dirs: Vec<String>,
    depth: u32,
) -> Result<Vec<InstalledGodotVersion>, String> {
    let mut existing = godot_versions::read_registry(&app);
    let existing_paths: Vec<String> = existing.iter().map(|v| v.executable_path.clone()).collect();
    let max_depth = depth as usize;

    let candidates = collect_matching_paths(&dirs, max_depth, looks_like_executable);

    let total = candidates.len();
    let _ = app.emit("version-scan-progress", (0usize, total));

    let mut added = vec![];
    for (i, candidate) in candidates.into_iter().enumerate() {
        match register_version_candidate(&app, candidate, &mut existing, &existing_paths) {
            Ok(Some(v)) => added.push(v),
            Ok(None) => {}
            Err(e) => eprintln!("Error registering version: {e}"),
        }
        let _ = app.emit("version-scan-progress", (i + 1, total));
    }
    let _ = app.emit("watcher:version-scan-done", ());
    if !added.is_empty() {
        let _ = app.emit("watcher:project-scan-done", ());
    }
    Ok(added)
}

pub async fn import_version(
    app: AppHandle,
    path: String,
) -> Result<Vec<InstalledGodotVersion>, String> {
    tokio::task::spawn_blocking(move || import_version_blocking(app, path))
        .await
        .map_err(|e| e.to_string())?
}

fn import_version_blocking(
    app: AppHandle,
    path: String,
) -> Result<Vec<InstalledGodotVersion>, String> {
    let root = PathBuf::from(&path);
    if !root.exists() {
        return Err("That folder doesn't exist.".into());
    }

    let mut existing = godot_versions::read_registry(&app);
    let existing_paths: Vec<String> = existing.iter().map(|v| v.executable_path.clone()).collect();

    let mut candidates: Vec<PathBuf> = vec![];
    if looks_like_executable(&root) {
        candidates.push(root.clone());
    } else {
        candidates = collect_matching_paths(&[path], 4, looks_like_executable);
    }

    if candidates.is_empty() {
        return Err("Couldn't find a Godot executable in that folder.".into());
    }

    let total = candidates.len();
    let _ = app.emit("version-scan-progress", (0usize, total));

    let mut imported = vec![];
    let mut last_err: Option<String> = None;

    for (i, candidate) in candidates.into_iter().enumerate() {
        match register_version_candidate(&app, candidate, &mut existing, &existing_paths) {
            Ok(Some(v)) => imported.push(v),
            Ok(None) => {}
            Err(e) => last_err = Some(e),
        }
        let _ = app.emit("version-scan-progress", (i + 1, total));
    }

    if imported.is_empty() {
        return Err(last_err.unwrap_or_else(|| "This version is already imported.".into()));
    }
    let _ = app.emit("watcher:version-scan-done", ());
    let _ = app.emit("watcher:project-scan-done", ());
    Ok(imported)
}

fn slugify_build_name(name: &str) -> String {
    let mut slug = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() || c == '.' {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "build".to_string()
    } else {
        slug
    }
}

fn unique_custom_tag(name: &str, is_mono: bool, taken: &[String]) -> String {
    let suffix = if is_mono { "-mono" } else { "" };
    let base = format!("custom-{}", slugify_build_name(name));
    let mut tag = format!("{base}{suffix}");
    let mut n = 2;
    while taken.iter().any(|t| t == &tag) {
        tag = format!("{base}-{n}{suffix}");
        n += 1;
    }
    tag
}

pub async fn add_custom_build(
    app: AppHandle,
    path: String,
    name: Option<String>,
) -> Result<InstalledGodotVersion, String> {
    tokio::task::spawn_blocking(move || add_custom_build_blocking(app, path, name))
        .await
        .map_err(|e| e.to_string())?
}

fn add_custom_build_blocking(
    app: AppHandle,
    path: String,
    name: Option<String>,
) -> Result<InstalledGodotVersion, String> {
    let candidate = PathBuf::from(&path);
    let exe_path = if candidate.is_dir() {
        resolve_macos_bundle_exe(&candidate)
            .ok_or("Couldn't find a Godot executable inside that app bundle.")?
    } else if candidate.is_file() {
        candidate.clone()
    } else {
        return Err("That file doesn't exist.".into());
    };
    let exe_str = exe_path.to_string_lossy().to_string();

    let existing = godot_versions::read_registry(&app);
    if existing.iter().any(|v| v.executable_path == exe_str) {
        return Err("That build is already in your list.".into());
    }

    let raw_version = probe_version(&exe_path);
    if raw_version.is_empty() {
        return Err(
            "Couldn't read a Godot version from that file. Pick the Godot editor executable you built."
                .into(),
        );
    }

    let display_name = name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .or_else(|| {
            candidate
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
        })
        .unwrap_or_else(|| "Custom build".to_string());
    let is_mono = raw_version.to_lowercase().contains("mono") || is_mono_build(&exe_path);
    let taken: Vec<String> = existing.iter().map(|v| v.tag.clone()).collect();
    let tag = unique_custom_tag(&display_name, is_mono, &taken);

    let installed = InstalledGodotVersion {
        tag,
        version: raw_version,
        executable_path: exe_str,
        is_mono,
        installed_at: chrono::Utc::now().to_rfc3339(),
        custom_name: Some(display_name),
        install_root: None,
        supports_console: false,
        managed_by: Some(godot_versions::CUSTOM_BUILD.to_string()),
    };
    if !godot_versions::register_version(&app, installed.clone())? {
        return Err("That build is already in your list.".into());
    }
    let _ = app.emit("watcher:version-scan-done", ());
    Ok(installed)
}

#[cfg(test)]
mod custom_build_tests {
    use super::*;

    #[test]
    fn a_build_that_writes_more_than_a_pipe_holds_is_still_read() {
        // About 200 KB of warnings ahead of the version: a child cannot finish unless it is read.
        let (extension, body) = if cfg!(windows) {
            let padding = "x".repeat(100);
            ("cmd", format!("@echo off\r\nfor /l %%i in (1,1,2000) do @echo {padding} 1>&2\r\necho 4.4.stable.official\r\n"))
        } else {
            ("sh", "#!/bin/sh\nhead -c 200000 /dev/zero >&2\necho 4.4.stable.official\n".to_string())
        };
        let exe = std::env::temp_dir().join(format!("golem-stub-{}.{extension}", std::process::id()));
        fs::write(&exe, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let version = probe_version(&exe);
        let _ = fs::remove_file(&exe);
        assert_eq!(version, "4.4.stable.official");
    }

    #[test]
    fn a_second_custom_build_of_the_same_version_is_registered_but_a_copy_is_not() {
        let test = crate::test_support::TestApp::new();
        let stub = |folder: &str, note: &str| {
            let dir = test.root.join(folder);
            fs::create_dir_all(&dir).unwrap();
            let line = "4.8.rc.custom_build.abc123";
            let (name, body) = if cfg!(windows) {
                ("godot.cmd", format!("@echo off\r\nrem {note}\r\necho {line}\r\n"))
            } else {
                ("godot.sh", format!("#!/bin/sh\n# {note}\necho {line}\n"))
            };
            let exe = dir.join(name);
            fs::write(&exe, body).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
            }
            exe
        };
        let mut existing = vec![];
        let mut register = |exe: PathBuf| register_version_candidate(&test.app, exe, &mut existing, &[]).unwrap();

        let first = register(stub("one", "a")).expect("first build");
        let second = register(stub("two", "b")).expect("a different build of the same version");
        assert!(register(stub("copy-of-two", "b")).is_none(), "a copy is not a new build");

        assert_ne!(first.tag, second.tag);
        assert_eq!(second.version, "4.8.rc.custom_build.abc123");
        assert_eq!(second.managed_by.as_deref(), Some(godot_versions::CUSTOM_BUILD));
        assert_eq!(godot_versions::read_registry(&test.app).len(), 2);
    }

    #[test]
    fn mono_comes_from_the_name_not_the_path() {
        let plain: PathBuf = ["C:", "Users", "monolith", "godot", "Godot_v4.4-stable_win64.exe"].iter().collect();
        let mono: PathBuf = ["C:", "g", "Godot_v4.4-stable_mono_win64.exe"].iter().collect();
        assert!(!is_mono_build(&plain));
        assert!(is_mono_build(&mono));
        assert!(is_mono_build(Path::new("/opt/godot_mono/Godot")));
    }

    #[test]
    fn export_templates_beside_a_built_editor_are_not_engines() {
        let test = crate::test_support::TestApp::new();
        let found = |name: &str| {
            let path = test.root.join(name);
            fs::write(&path, "").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            }
            looks_like_executable(&path)
        };
        let extension = if cfg!(windows) { ".exe" } else { "" };
        // On macOS only app bundles are picked up, so a loose editor binary is not one.
        assert_eq!(found(&format!("godot.windows.editor.x86_64{extension}")), !cfg!(target_os = "macos"));
        assert!(!found(&format!("godot.windows.template_debug.x86_64{extension}")));
        assert!(!found(&format!("godot.windows.template_release.x86_64{extension}")));
    }

    #[test]
    fn installers_and_the_app_are_skipped() {
        assert!(is_installer_or_self(Path::new("godot-setup.exe")));
        assert!(is_installer_or_self(Path::new("GodotHub.exe")));
        assert!(!is_installer_or_self(Path::new("Godot_v4.4-stable_win64.exe")));
    }

    #[test]
    fn slugs_are_lowercase_and_dash_separated() {
        assert_eq!(slugify_build_name("My Engine (4.5)"), "my-engine-4.5");
        assert_eq!(slugify_build_name("  "), "build");
        assert_eq!(slugify_build_name("godot.linuxbsd.editor.x86_64"), "godot.linuxbsd.editor.x86-64");
    }

    #[test]
    fn custom_tags_stay_unique() {
        let taken = vec!["custom-my-engine".to_string()];
        assert_eq!(unique_custom_tag("My Engine", false, &taken), "custom-my-engine-2");
        assert_eq!(unique_custom_tag("My Engine", true, &taken), "custom-my-engine-mono");
    }
}

/// Registers each folder found, reporting progress after every one.
fn register_found<T>(
    dirs: Vec<PathBuf>,
    mut register: impl FnMut(&Path) -> Option<T>,
    mut progress: impl FnMut(usize),
) -> Vec<T> {
    let mut added = vec![];
    for (done, dir) in dirs.into_iter().enumerate() {
        if let Some(p) = register(&dir) {
            added.push(p);
        }
        progress(done + 1);
    }
    added
}

#[cfg(test)]
mod progress_tests {
    #[test]
    fn progress_counts_folders_that_failed_to_register() {
        let dirs = vec![std::path::PathBuf::from("a"), std::path::PathBuf::from("b")];
        let mut seen = vec![];
        let added = super::register_found(dirs, |_| None::<()>, |done| seen.push(done));
        assert!(added.is_empty());
        assert_eq!(seen, vec![1, 2]);
    }
}
