//! Uploading a finished export to itch.io with butler. Syntax follows https://itch.io/docs/butler/pushing.html:
//! `butler push <folder or zip> <user/game:channel> [--userversion <v>]`.
//! Signing in is butler's own (`butler login`); no API key is stored or read here.

use crate::project_health::{setting, settings, strings};
use crate::AppHandle;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItchPreview {
    /// The file or folder that would be pushed.
    pub path: String,
    pub is_folder: bool,
    /// How many items are at the top of that folder.
    pub items: u32,
    pub version: Option<String>,
    pub platform: String,
    pub suggested_channel: String,
    pub butler: Option<String>,
    /// Whether butler's credentials file exists. Its contents are never read.
    pub signed_in: bool,
}

fn binary_name() -> &'static str {
    if cfg!(windows) { "butler.exe" } else { "butler" }
}

/// Where the itch app keeps its data.
fn itch_app_dir() -> Option<PathBuf> {
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
    if cfg!(windows) {
        env("APPDATA").map(|dir| dir.join("itch"))
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|home| home.join("Library").join("Application Support").join("itch"))
    } else {
        env("XDG_CONFIG_HOME").or_else(|| env("HOME").map(|home| home.join(".config"))).map(|dir| dir.join("itch"))
    }
}

/// The butler the itch app installed: `broth/butler/versions/<.chosen-version>/butler`.
fn itch_app_butler(app_dir: &Path) -> Option<PathBuf> {
    let broth = app_dir.join("broth").join("butler");
    let chosen = std::fs::read_to_string(broth.join(".chosen-version")).ok()?;
    let chosen = chosen.trim();
    if chosen.is_empty() || chosen.contains(['/', '\\']) || chosen.starts_with('.') {
        return None;
    }
    Some(broth.join("versions").join(chosen).join(binary_name()))
}

/// A chosen path is the only candidate, so a broken one is reported instead of silently replaced.
fn locate(chosen: Option<&str>, path_var: Option<&std::ffi::OsStr>, app_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(chosen) = chosen.map(str::trim).filter(|path| !path.is_empty()) {
        let script = |path: &Path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"));
        return Some(PathBuf::from(chosen)).filter(|path| path.is_absolute() && path.is_file() && !script(path));
    }
    path_var
        .into_iter()
        .flat_map(std::env::split_paths)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(binary_name()))
        .chain(app_dir.and_then(itch_app_butler))
        .find(|path| path.is_file())
}

pub fn find_butler(chosen: Option<&str>) -> Option<PathBuf> {
    locate(chosen, std::env::var_os("PATH").as_deref(), itch_app_dir().as_deref())
}

/// The credentials file `butler login` writes (https://itch.io/docs/butler/login.html).
fn credentials_file() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?);
    let config = if cfg!(target_os = "macos") { home.join("Library").join("Application Support") } else { home.join(".config") };
    Some(config.join("itch").join("butler_creds"))
}

pub fn suggest_channel(platform: &str) -> &'static str {
    match platform.to_lowercase().as_str() {
        "web" | "html5" => "html5",
        "windows" | "windows desktop" => "windows",
        "linux" | "linux/x11" | "linux/bsd" => "linux",
        "macos" | "mac osx" => "osx",
        "android" => "android",
        _ => "",
    }
}

/// Letters, digits, `-`, `_` and `.`, never starting with a dash or a dot.
fn is_slug(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 100
        && !text.starts_with(['-', '.'])
        && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// `user/game:channel`, or an error naming the part that is not allowed.
fn push_target(target: &str, channel: &str) -> Result<String, String> {
    let (target, channel) = (target.trim(), channel.trim());
    if !target.split_once('/').is_some_and(|(user, game)| is_slug(user) && is_slug(game)) {
        return Err("Enter the itch.io target as user/game.".into());
    }
    if !is_slug(channel) {
        return Err("The channel can use letters, digits, dashes, dots and underscores.".into());
    }
    Ok(format!("{target}:{channel}"))
}

/// `config/version` from project.godot, when it is something that can be passed as a version.
fn project_version(root: &Path) -> Option<String> {
    let text = std::fs::read_to_string(root.join("project.godot")).ok()?;
    let fields = settings(&text);
    let version = strings(setting(&fields, "application", "config/version")?).into_iter().next()?;
    let safe = version.len() <= 64
        && !version.starts_with('-')
        && version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+'));
    (safe && !version.is_empty()).then_some(version)
}

/// butler takes a folder or a .zip, so a zip is pushed as it is. Anything else needs the files Godot wrote beside it, so its folder is pushed,
/// unless that folder holds the project.
fn push_source(output: &Path, project: &Path) -> Result<PathBuf, String> {
    if !output.is_absolute() || !output.exists() {
        return Err("The export artifact has been moved or deleted".into());
    }
    let packaged = output.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
    if packaged && output.is_file() {
        return Ok(output.to_path_buf());
    }
    let folder = output.parent().ok_or("Invalid artifact path")?;
    let canonical = |path: &Path| crate::resolve::canonical_plain(path).map_err(|e| e.to_string());
    let has_sources = std::fs::read_dir(folder).map_err(|e| e.to_string())?.flatten().any(|entry| {
        let path = entry.path();
        path.extension().is_some_and(|ext| ["gd", "tscn", "cs", "gdshader"].iter().any(|kind| ext.eq_ignore_ascii_case(kind)))
    });
    if canonical(project)?.starts_with(canonical(folder)?) || folder.join("project.godot").exists() || has_sources {
        return Err("The export is in a folder that holds project sources, so uploading it would publish your source. Export into its own folder.".into());
    }
    Ok(folder.to_path_buf())
}

fn push_args(source: &Path, target: &str, version: Option<&str>) -> Vec<String> {
    let mut args = vec!["push".to_string(), source.to_string_lossy().into_owned(), target.to_string()];
    if let Some(version) = version {
        args.extend(["--userversion".to_string(), version.to_string()]);
    }
    args
}

struct Upload {
    run: crate::export_runner::ExportRun,
    project: PathBuf,
    source: PathBuf,
    version: Option<String>,
}

/// What a finished export would upload, shared by the preview and the push.
fn upload(app: &AppHandle, run_id: String) -> Result<Upload, String> {
    let run = crate::export_runner::get_project_export(app.clone(), run_id)?;
    if run.status != "succeeded" {
        return Err("No successful export artifact is available".into());
    }
    let project = crate::projects::read_projects(app).into_iter().find(|p| p.id == run.project_id).ok_or("Project not found")?;
    let project = PathBuf::from(project.path);
    let source = push_source(Path::new(&run.output_path), &project)?;
    let version = project_version(&project);
    Ok(Upload { run, project, source, version })
}

pub fn preview(app: AppHandle, run_id: String) -> Result<ItchPreview, String> {
    let chosen = crate::settings::read_settings(&app).butler_path;
    let upload = upload(&app, run_id)?;
    let platform = crate::export_runner::preset_platform(&upload.project, &upload.run.preset_name).unwrap_or_default();
    let is_folder = upload.source.is_dir();
    let items = if is_folder { std::fs::read_dir(&upload.source).map_err(|e| e.to_string())?.count() as u32 } else { 1 };
    Ok(ItchPreview {
        path: upload.source.to_string_lossy().into_owned(),
        is_folder,
        items,
        version: upload.version,
        suggested_channel: suggest_channel(&platform).into(),
        platform,
        butler: find_butler(chosen.as_deref()).map(|path| path.to_string_lossy().into_owned()),
        signed_in: credentials_file().is_some_and(|path| path.is_file()),
    })
}

fn console_id(project_id: &str) -> String {
    format!("tool:{project_id}:itch")
}

/// Whether this project's export folder is being read by an upload right now.
pub(crate) fn uploading(project_id: &str) -> bool {
    crate::tool_runner::is_running(&console_id(project_id))
}

/// Starts `butler push` as a console job and returns its console id. `version` is the one the user confirmed.
pub fn push(app: AppHandle, run_id: String, target: String, channel: String, version: Option<String>) -> Result<String, String> {
    let settings = crate::settings::read_settings(&app);
    if !settings.itch_enabled {
        return Err("Uploading to itch.io is turned off in Settings.".into());
    }
    let target = push_target(&target, &channel)?;
    let butler = find_butler(settings.butler_path.as_deref()).ok_or("butler was not found")?;
    let upload = upload(&app, run_id)?;
    if upload.version != version {
        return Err("The project version changed. Close this window and check the upload again.".into());
    }
    let exporting = crate::export_runner::get_project_exports(app.clone(), upload.run.project_id.clone());
    if exporting.iter().any(|run| run.status == "running") {
        return Err("Wait for the running export to finish before uploading.".into());
    }
    let args = push_args(&upload.source, &target, upload.version.as_deref());
    let folder = if upload.source.is_dir() { upload.source.as_path() } else { upload.source.parent().ok_or("Invalid artifact path")? };
    crate::tool_runner::run_program_job(&app, &upload.run.project_id, "itch", "itch.io upload", &butler, &args, folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct NoEvents;
    impl crate::EventSink for NoEvents {
        fn emit(&self, _event: &str, _payload: &serde_json::value::RawValue) {}
    }
    struct NoHost;
    impl crate::Host for NoHost {
        fn show_main_window(&self) {}
        fn hide_main_window(&self) {}
        fn exit(&self, _code: i32) {}
        fn refresh_menus(&self) {}
    }

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("godothub-itch-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&dir).unwrap();
            Self(crate::resolve::canonical_plain(&dir).unwrap())
        }
        fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn targets_cannot_be_read_as_flags() {
        assert_eq!(push_target(" some-user/My_game ", "windows").unwrap(), "some-user/My_game:windows");
        for (target, channel) in [
            ("-x/game", "html5"),
            ("user/-game", "html5"),
            ("--verbose", "html5"),
            ("user", "html5"),
            ("user/", "html5"),
            ("/game", "html5"),
            ("user/game/extra", "html5"),
            ("user/game:beta", "html5"),
            ("user/my game", "html5"),
            ("user/game", ""),
            ("user/game", "-beta"),
            ("user/game", "a:b"),
            ("user/game", "a b"),
        ] {
            assert!(push_target(target, channel).is_err(), "{target} {channel}");
        }
    }

    #[test]
    fn channels_follow_the_platform() {
        for (platform, channel) in [
            ("Web", "html5"),
            ("HTML5", "html5"),
            ("Windows Desktop", "windows"),
            ("Linux/X11", "linux"),
            ("Linux", "linux"),
            ("macOS", "osx"),
            ("Mac OSX", "osx"),
            ("Android", "android"),
            ("iOS", ""),
        ] {
            assert_eq!(suggest_channel(platform), channel, "{platform}");
        }
    }

    #[test]
    fn push_arguments_keep_paths_whole() {
        let source = Path::new("/my builds/win");
        assert_eq!(push_args(source, "a/b:windows", None), ["push", "/my builds/win", "a/b:windows"]);
        assert_eq!(push_args(source, "a/b:windows", Some("1.2.0"))[3..], ["--userversion", "1.2.0"]);
    }

    #[test]
    fn version_comes_from_project_godot_and_unsafe_text_is_dropped() {
        let temp = Temp::new();
        assert_eq!(project_version(&temp.0), None);
        temp.write("project.godot", "[application]\n\nconfig/name=\"Demo\"\nconfig/version=\"1.2.0-beta\"\n");
        assert_eq!(project_version(&temp.0).as_deref(), Some("1.2.0-beta"));
        temp.write("project.godot", "[application]\nconfig/version=\"--fix-permissions\"\n");
        assert_eq!(project_version(&temp.0), None);
        temp.write("project.godot", "[application]\nconfig/version=\"1.0 final\"\n");
        assert_eq!(project_version(&temp.0), None);
    }

    #[test]
    fn packaged_builds_are_pushed_alone_and_others_with_their_folder() {
        let temp = Temp::new();
        temp.write("game/project.godot", "");
        let project = temp.0.join("game");
        let zip = temp.write("game/builds/mac/demo.zip", "z");
        assert_eq!(push_source(&zip, &project).unwrap(), zip);
        let exe = temp.write("game/builds/win/demo.exe", "x");
        assert_eq!(push_source(&exe, &project).unwrap(), project.join("builds").join("win"));
        // The project folder itself, and any folder above it, would publish the source.
        assert!(push_source(&temp.write("game/demo.exe", "x"), &project).is_err());
        assert!(push_source(&temp.write("demo.exe", "x"), &project).is_err());
        assert!(push_source(&temp.0.join("gone.exe"), &project).is_err());
        temp.write("game/scripts/player.gd", "");
        assert!(push_source(&temp.write("game/scripts/demo.exe", "x"), &project).is_err());
    }

    #[test]
    fn butler_is_found_in_the_chosen_path_then_path_then_the_itch_app() {
        let temp = Temp::new();
        let bin = binary_name();
        let app_dir = temp.0.join("itch");
        let managed = temp.write(&format!("itch/broth/butler/versions/15.2.0/{bin}"), "");
        assert_eq!(locate(None, None, Some(&app_dir)), None);
        temp.write("itch/broth/butler/.chosen-version", "15.2.0\n");
        assert_eq!(locate(None, None, Some(&app_dir)), Some(managed));

        let on_path = temp.write(&format!("tools/{bin}"), "");
        let path_var = std::env::join_paths([temp.0.join("tools")]).unwrap();
        assert_eq!(locate(Some("  "), Some(&path_var), Some(&app_dir)), Some(on_path));

        let chosen = temp.write("mine/my-butler", "");
        let chosen_text = chosen.to_string_lossy().into_owned();
        assert_eq!(locate(Some(&chosen_text), Some(&path_var), None), Some(chosen));
        let missing = temp.0.join("nope").to_string_lossy().into_owned();
        assert_eq!(locate(Some(&missing), Some(&path_var), Some(&app_dir)), None);
        let script = temp.write("mine/butler.bat", "").to_string_lossy().into_owned();
        assert_eq!(locate(Some(&script), None, None), None);
    }

    /// A stand-in butler that prints each argument on its own line, then waits if the first one is `wait`.
    fn fake_butler(temp: &Temp) -> PathBuf {
        #[cfg(windows)]
        let fake = temp.write(
            "butler.cmd",
            "@echo off\r\nif \"%~1\"==\"wait\" ping -n 30 127.0.0.1 >nul\r\n:next\r\nif \"%~1\"==\"\" exit /b 0\r\necho %~1\r\nshift\r\ngoto next\r\n",
        );
        #[cfg(unix)]
        let fake = {
            use std::os::unix::fs::PermissionsExt;
            let fake = temp.write("butler", "#!/bin/sh\n[ \"$1\" = wait ] && sleep 30\nfor a in \"$@\"; do echo \"$a\"; done\n");
            fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
            fake
        };
        fake
    }

    fn finished(app: &AppHandle, id: &str) -> Vec<String> {
        for _ in 0..200 {
            let console = crate::console::get_project_console(app.clone(), id.to_string(), None);
            if !console.running {
                return console.lines.into_iter().map(|line| line.text.trim_end().to_string()).collect();
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        panic!("the job did not finish");
    }

    /// The push arguments reach the program one by one, its output lands in the console, and it can be stopped.
    #[test]
    fn a_fake_butler_runs_as_a_console_job_that_can_be_stopped() {
        let temp = Temp::new();
        let app = AppHandle::new(
            crate::Paths::at(temp.0.join("data"), temp.0.join("data"), temp.0.join("cache")),
            std::sync::Arc::new(NoEvents),
            std::sync::Arc::new(NoHost),
        );
        app.manage(crate::console::ConsoleBuffers::default());
        let fake = fake_butler(&temp);
        let project = uuid::Uuid::new_v4().to_string();
        let run = |args: &[String]| crate::tool_runner::run_program_job(&app, &project, "itch", "itch.io upload", &fake, args, &temp.0);

        let args = push_args(&temp.0.join("a b; c"), "a/b:html5", Some("1.0"));
        let id = run(&args).unwrap();
        assert_eq!(id, format!("tool:{project}:itch"));
        let lines = finished(&app, &id);
        assert_eq!(lines[..args.len()], args[..]);
        assert_eq!(lines.last().unwrap(), "[GOLEM] itch.io upload finished.");

        // The job is released just after its console reports the end.
        std::thread::sleep(std::time::Duration::from_millis(500));
        let id = run(&["wait".to_string()]).unwrap();
        assert!(run(&["wait".to_string()]).is_err(), "one upload per project at a time");
        assert!(uploading(&project), "exports wait for the upload");
        crate::tool_runner::stop_project_tool(id.clone()).unwrap();
        assert_eq!(finished(&app, &id).last().unwrap(), "[GOLEM] itch.io upload stopped.");
    }
}
