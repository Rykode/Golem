use crate::asset_library::{fetch_detail, AssetDetail, ASSET_LIB_API};
use crate::persist::Versioned;
use crate::project_health::{setting, settings, strings};
use futures_util::{stream, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use crate::AppHandle;

#[derive(Serialize, Deserialize, Default, Clone)]
struct AddonSource {
    asset_id: String,
    title: String,
    #[serde(default)]
    revision: Option<u64>,
    #[serde(default)]
    version: String,
    /// What plugin.cfg said right after the install, to notice a folder changed outside GOLEM.
    #[serde(default)]
    plugin_version: Option<String>,
}

#[derive(Serialize, Deserialize, Default)]
struct AddonSources {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    projects: HashMap<String, HashMap<String, AddonSource>>,
}

impl Versioned for AddonSources {
    const VERSION: u32 = 1;
}

#[derive(Serialize)]
pub struct ProjectAddon {
    pub folder: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub version: String,
    pub has_plugin: bool,
    pub enabled: bool,
    pub asset_id: Option<String>,
}

#[derive(Serialize)]
pub struct AddonUpdate {
    pub folder: String,
    pub asset_id: String,
    pub title: String,
    pub latest_version: String,
    pub update_available: bool,
    pub matched_by: String,
    pub browse_url: Option<String>,
}

fn sources_path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_data_dir().ok().map(|dir| dir.join("addon_sources.json"))
}

fn project_key(dir: &Path) -> String {
    fs::canonicalize(dir)
        .unwrap_or_else(|_| dir.to_path_buf())
        .to_string_lossy()
        .to_lowercase()
}

fn sources_for(app: &AppHandle, dir: &Path) -> HashMap<String, AddonSource> {
    let Some(path) = sources_path(app) else {
        return HashMap::new();
    };
    crate::persist::load_json::<AddonSources>(&path)
        .value
        .projects
        .remove(&project_key(dir))
        .unwrap_or_default()
}

pub(crate) fn record_install(
    app: &AppHandle,
    project_dir: &Path,
    asset_id: &str,
    detail: &AssetDetail,
    folders: &[String],
) {
    if folders.is_empty() {
        return;
    }
    let Some(path) = sources_path(app) else {
        return;
    };
    let key = project_key(project_dir);
    let _ = crate::persist::update_json::<AddonSources, _>(&path, |sources| {
        let entry = sources.projects.entry(key).or_default();
        for folder in folders {
            let cfg = project_dir.join("addons").join(folder).join("plugin.cfg");
            entry.insert(
                folder.clone(),
                AddonSource {
                    asset_id: asset_id.to_string(),
                    title: detail.title().to_string(),
                    revision: detail.revision(),
                    version: detail.version_string().to_string(),
                    plugin_version: fs::read_to_string(cfg).ok().map(|text| first(&settings(&text), "version")),
                },
            );
        }
    });
}

/// The addon folders an earlier install of this asset put in the project.
pub(crate) fn recorded_folders(app: &AppHandle, dir: &Path, asset_id: &str) -> Vec<String> {
    sources_for(app, dir)
        .into_iter()
        .filter(|(_, source)| source.asset_id == asset_id)
        .map(|(folder, _)| folder)
        .collect()
}

/// Godot Asset Store installs are recorded too, but the Asset Library cannot be asked about them.
fn from_store(asset_id: &str) -> bool {
    asset_id.starts_with("store:")
}

fn project_dir(app: &AppHandle, id: &str) -> Result<(crate::models::Project, PathBuf), String> {
    let project = crate::projects::read_projects(app)
        .into_iter()
        .find(|p| p.id == id)
        .ok_or("Project is no longer registered")?;
    let dir = PathBuf::from(&project.path);
    if !dir.is_dir() {
        return Err("The project folder no longer exists".into());
    }
    Ok((project, dir))
}

fn first(fields: &[crate::project_health::Setting], key: &str) -> String {
    setting(fields, "plugin", key)
        .and_then(|v| strings(v).into_iter().next())
        .unwrap_or_default()
}

fn inventory(root: &Path, sources: &HashMap<String, AddonSource>) -> Vec<ProjectAddon> {
    let project_text = fs::read_to_string(root.join("project.godot")).unwrap_or_default();
    let enabled: HashSet<String> = setting(&settings(&project_text), "editor_plugins", "enabled")
        .map(strings)
        .unwrap_or_default()
        .into_iter()
        .collect();
    let Ok(entries) = fs::read_dir(root.join("addons")) else {
        return vec![];
    };
    let mut addons: Vec<ProjectAddon> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .take(500)
        .map(|entry| {
            let folder = entry.file_name().to_string_lossy().to_string();
            let cfg = entry.path().join("plugin.cfg");
            let fields = fs::read_to_string(&cfg).map(|t| settings(&t)).unwrap_or_default();
            let name = first(&fields, "name");
            ProjectAddon {
                name: if name.is_empty() { folder.clone() } else { name },
                description: first(&fields, "description"),
                author: first(&fields, "author"),
                version: first(&fields, "version"),
                has_plugin: cfg.is_file(),
                enabled: enabled.contains(&format!("res://addons/{folder}/plugin.cfg")),
                // A store id means nothing to the Asset Library, which is what this id is used with.
                asset_id: sources.get(&folder).map(|s| s.asset_id.clone()).filter(|id| !from_store(id)),
                folder,
            }
        })
        .collect();
    addons.sort_by_key(|a| a.name.to_lowercase());
    addons
}

pub async fn list_project_addons(app: AppHandle, id: String) -> Result<Vec<ProjectAddon>, String> {
    tokio::task::spawn_blocking(move || {
        let (_, dir) = project_dir(&app, &id)?;
        Ok(inventory(&dir, &sources_for(&app, &dir)))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn version_parts(value: &str) -> Option<Vec<u64>> {
    let digits: Vec<u64> = value
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(|c: char| !c.is_ascii_digit())
        .take_while(|part| !part.is_empty())
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    (!digits.is_empty()).then_some(digits)
}

fn is_newer(latest: &str, current: &str) -> Option<bool> {
    let (mut a, mut b) = (version_parts(latest)?, version_parts(current)?);
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    // 2.0-beta1 and 2.0-beta3 have the same numbers, which says nothing about which is newer.
    if a == b && version_suffix(latest) != version_suffix(current) {
        return None;
    }
    Some(a > b)
}

fn version_suffix(value: &str) -> &str {
    value.trim().trim_start_matches(['v', 'V']).trim_start_matches(|c: char| c.is_ascii_digit() || c == '.')
}

fn normalize(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

#[derive(Deserialize)]
struct SearchItem {
    #[serde(rename = "asset_id")]
    asset_id: String,
    #[serde(default)]
    title: String,
}

#[derive(Deserialize)]
struct SearchResponse {
    #[serde(default)]
    result: Vec<SearchItem>,
}

/// `Ok(None)` when the library has no addon of that name, `Err` when it could not be asked.
async fn find_by_name(http: &reqwest::Client, name: &str, godot: Option<&str>) -> Result<Option<String>, ()> {
    let mut params = vec![("filter", name), ("type", "addon"), ("max_results", "10")];
    if let Some(version) = godot {
        params.push(("godot_version", version));
    }
    let url = url::Url::parse_with_params(&format!("{ASSET_LIB_API}/asset"), &params).map_err(drop)?;
    let response = http.get(url).send().await.and_then(reqwest::Response::error_for_status).map_err(drop)?;
    let response: SearchResponse = response.json().await.map_err(drop)?;
    let wanted = normalize(name);
    Ok(response
        .result
        .into_iter()
        .find(|item| normalize(&item.title) == wanted)
        .map(|item| item.asset_id))
}

/// Whether the library's release is newer than the installed one. `None` when the two cannot be compared.
fn newer_release(detail: &AssetDetail, source: Option<&AddonSource>, installed: &str) -> Option<bool> {
    let latest = detail.version_string();
    let Some(source) = source else {
        return is_newer(latest, installed);
    };
    // The recorded release no longer describes a folder whose plugin.cfg changed since.
    if source.plugin_version.as_deref().is_some_and(|recorded| recorded != installed) {
        return is_newer(latest, installed);
    }
    match (detail.revision(), source.revision) {
        (Some(remote), Some(local)) => Some(remote > local),
        _ if latest.is_empty() => None,
        _ => Some(is_newer(latest, &source.version).unwrap_or(latest != source.version)),
    }
}

pub async fn check_addon_updates(app: AppHandle, id: String) -> Result<Vec<AddonUpdate>, String> {
    let lookup = app.clone();
    let (project, dir) = tokio::task::spawn_blocking(move || project_dir(&lookup, &id))
        .await
        .map_err(|e| e.to_string())??;
    let sources = sources_for(&app, &dir);
    let addons = inventory(&dir, &sources);
    let godot = godot_minor(&project.godot_version);
    let http = crate::http::client()?;
    let updates = stream::iter(addons)
        .map(|addon| {
            let http = http.clone();
            let source = sources.get(&addon.folder).cloned();
            let godot = godot.clone();
            async move {
                let (asset_id, matched_by) = match &source {
                    Some(s) if from_store(&s.asset_id) => return None,
                    Some(s) => (s.asset_id.clone(), "install"),
                    None => (find_by_name(&http, &addon.name, godot.as_deref()).await.ok()??, "name"),
                };
                let detail = fetch_detail(&http, &asset_id).await?;
                let latest = detail.version_string().to_string();
                let update_available = newer_release(&detail, source.as_ref(), &addon.version).unwrap_or(false);
                Some(AddonUpdate {
                    folder: addon.folder,
                    asset_id,
                    title: detail.title().to_string(),
                    latest_version: latest,
                    update_available,
                    matched_by: matched_by.into(),
                    browse_url: detail.browse_url().map(str::to_string),
                })
            }
        })
        .buffer_unordered(4)
        .filter_map(|update| async move { update })
        .collect::<Vec<_>>()
        .await;
    Ok(updates)
}

fn godot_minor(tag: &str) -> Option<String> {
    crate::project_health::version(tag).map(|(a, b)| format!("{a}.{b}"))
}

/// Library requests in flight at once while checking every project.
const CHECK_CONCURRENCY: usize = 4;

#[derive(Serialize, Debug)]
pub struct AddonCheck {
    pub folder: String,
    pub name: String,
    pub installed_version: String,
    pub latest_version: String,
    /// "update", "current", "unknown" (no known source), "failed" (could not ask the library)
    /// or "uncomparable" (the versions cannot be ordered).
    pub status: String,
    pub asset_id: Option<String>,
    pub title: String,
    /// "install" when GOLEM recorded the install, "name" when the addon was only matched by its name.
    pub matched_by: String,
}

#[derive(Serialize, Debug)]
pub struct ProjectAddonCheck {
    pub project_id: String,
    pub project_name: String,
    pub error: Option<String>,
    pub addons: Vec<AddonCheck>,
}

trait Library: Sync {
    fn find(&self, name: &str, godot: Option<&str>) -> impl Future<Output = Result<Option<String>, ()>> + Send;
    fn detail(&self, asset_id: &str) -> impl Future<Output = Option<AssetDetail>> + Send;
}

impl Library for reqwest::Client {
    async fn find(&self, name: &str, godot: Option<&str>) -> Result<Option<String>, ()> {
        find_by_name(self, name, godot).await
    }

    async fn detail(&self, asset_id: &str) -> Option<AssetDetail> {
        fetch_detail(self, asset_id).await
    }
}

/// The name as written: the library's search treats "Dialogue Manager" and "DialogueManager" differently.
type NameKey = (String, Option<String>);

struct ScannedProject {
    project: crate::models::Project,
    godot: Option<String>,
    error: Option<String>,
    addons: Vec<(ProjectAddon, Option<AddonSource>)>,
}

impl ScannedProject {
    fn name_key(&self, addon: &ProjectAddon) -> NameKey {
        (addon.name.clone(), self.godot.clone())
    }
}

fn scan_projects(app: &AppHandle) -> Vec<ScannedProject> {
    let all = sources_path(app).map(|path| crate::persist::load_json::<AddonSources>(&path).value.projects).unwrap_or_default();
    crate::projects::read_projects(app)
        .into_iter()
        .map(|project| {
            let dir = PathBuf::from(&project.path);
            let folder = dir.join("addons");
            let error = if !dir.is_dir() {
                Some("The project folder no longer exists".to_string())
            } else if folder.exists() {
                fs::read_dir(&folder).err().map(|e| format!("Could not read the addons folder: {e}"))
            } else {
                None
            };
            let addons = if error.is_some() {
                Vec::new()
            } else {
                let sources = all.get(&project_key(&dir)).cloned().unwrap_or_default();
                inventory(&dir, &sources)
                    .into_iter()
                    .map(|addon| {
                        let source = sources.get(&addon.folder).cloned();
                        (addon, source)
                    })
                    .collect()
            };
            ScannedProject {
                godot: godot_minor(&project.godot_version),
                project,
                error,
                addons,
            }
        })
        .collect()
}

/// Each name is searched once and each asset fetched once, however many projects share it.
async fn check_projects(scanned: Vec<ScannedProject>, library: &impl Library) -> Vec<ProjectAddonCheck> {
    let mut names: HashSet<NameKey> = HashSet::new();
    let mut ids: HashSet<String> = HashSet::new();
    for project in &scanned {
        for (addon, source) in &project.addons {
            match source {
                Some(source) if from_store(&source.asset_id) => {}
                Some(source) => {
                    ids.insert(source.asset_id.clone());
                }
                None if !normalize(&addon.name).is_empty() => {
                    names.insert(project.name_key(addon));
                }
                None => {}
            }
        }
    }
    let matches: HashMap<NameKey, Result<Option<String>, ()>> = stream::iter(names)
        .map(|key| async move {
            let found = library.find(&key.0, key.1.as_deref()).await;
            (key, found)
        })
        .buffer_unordered(CHECK_CONCURRENCY)
        .collect()
        .await;
    ids.extend(matches.values().filter_map(|found| found.clone().ok().flatten()));
    let details: HashMap<String, Option<AssetDetail>> = stream::iter(ids)
        .map(|id| async move {
            let detail = library.detail(&id).await;
            (id, detail)
        })
        .buffer_unordered(CHECK_CONCURRENCY)
        .collect()
        .await;
    scanned
        .into_iter()
        .map(|scanned| {
            let addons = scanned
                .addons
                .iter()
                .map(|(addon, source)| {
                    let (asset_id, failed) = match source {
                        Some(source) => (Some(source.asset_id.clone()).filter(|id| !from_store(id)), false),
                        None => match matches.get(&scanned.name_key(addon)) {
                            Some(Ok(id)) => (id.clone(), false),
                            Some(Err(())) => (None, true),
                            None => (None, false),
                        },
                    };
                    check_row(addon, source.as_ref(), asset_id, failed, &details)
                })
                .collect();
            ProjectAddonCheck {
                project_id: scanned.project.id,
                project_name: scanned.project.name,
                error: scanned.error,
                addons,
            }
        })
        .filter(|check| check.error.is_some() || !check.addons.is_empty())
        .collect()
}

fn check_row(
    addon: &ProjectAddon,
    source: Option<&AddonSource>,
    asset_id: Option<String>,
    search_failed: bool,
    details: &HashMap<String, Option<AssetDetail>>,
) -> AddonCheck {
    let detail = asset_id.as_ref().and_then(|id| details.get(id)).and_then(Option::as_ref);
    let status = match (detail, &asset_id) {
        (Some(detail), _) => match newer_release(detail, source, &addon.version) {
            Some(true) => "update",
            Some(false) => "current",
            None => "uncomparable",
        },
        (None, Some(_)) => "failed",
        (None, None) if search_failed => "failed",
        (None, None) => "unknown",
    };
    let installed_version = match source {
        Some(source) if addon.version.is_empty() => source.version.clone(),
        _ => addon.version.clone(),
    };
    AddonCheck {
        folder: addon.folder.clone(),
        name: addon.name.clone(),
        installed_version,
        latest_version: detail.map(|d| d.version_string().to_string()).unwrap_or_default(),
        status: status.into(),
        title: detail.map(|d| d.title().to_string()).unwrap_or_default(),
        matched_by: match (source, &asset_id) {
            (Some(_), _) => "install",
            (None, Some(_)) => "name",
            (None, None) => "",
        }
        .into(),
        asset_id,
    }
}

/// Checks the addons of every project in the workspace. A project that cannot be read carries its own error.
pub async fn check_all_addon_updates(app: AppHandle) -> Result<Vec<ProjectAddonCheck>, String> {
    let scanned = tokio::task::spawn_blocking(move || scan_projects(&app)).await.map_err(|e| e.to_string())?;
    let http = crate::http::client()?;
    Ok(check_projects(scanned, &http).await)
}

fn restore(backup: &Path, target: &Path) -> Result<(), String> {
    if target.exists() {
        crate::templates::remove_dir_force(target).map_err(|e| e.to_string())?;
    }
    fs::rename(backup, target).map_err(|e| e.to_string())
}

pub async fn update_project_addon(
    app: AppHandle,
    id: String,
    folder: String,
    asset_id: String,
) -> Result<Vec<String>, String> {
    let http = crate::http::client()?;
    let detail = fetch_detail(&http, &asset_id).await;
    update_addon_from(app, id, folder, asset_id, detail).await
}

/// The update once the library has been asked for the new release.
async fn update_addon_from(
    app: AppHandle,
    id: String,
    folder: String,
    asset_id: String,
    detail: Option<AssetDetail>,
) -> Result<Vec<String>, String> {
    if folder.is_empty() || folder.contains(['/', '\\']) || folder.starts_with('.') {
        return Err("Invalid addon folder".into());
    }
    let (project, dir) = project_dir(&app, &id)?;
    let (handle, running) = (app.clone(), project.clone());
    tokio::task::spawn_blocking(move || crate::project_health::require_closed(&handle, &running))
        .await
        .map_err(|e| e.to_string())??;
    let addons = dir.join("addons");
    if !addons.join(&folder).is_dir() {
        return Err("This addon folder no longer exists".into());
    }
    let folders = replaced_folders(&addons, &folder, &asset_id, &sources_for(&app, &dir));
    move_aside(&addons, &folders)?;
    let installed = crate::asset_library::install_update(&app, &asset_id, detail, &project.name, &dir, &folder).await;
    let (downloaded, outcome) = match installed {
        Ok(result) => (result.addon_folders, Ok(result.kept_files)),
        Err(error) => (Vec::new(), Err(error)),
    };
    let restored = settle_backups(&addons, &folders, &downloaded, |backup| {
        discard_backup(backup, |path| trash::delete(path).map_err(|e| e.to_string()))
    });
    match (outcome, restored) {
        (Ok(kept), Ok(())) => Ok(kept),
        (Err(error), Ok(())) => Err(format!("{error}. The old version of the addon was kept")),
        (Ok(_), Err((e, backup))) => Err(format!("An addon folder could not be put back ({e}); it is still at {}", backup.display())),
        (Err(error), Err((e, backup))) => Err(format!(
            "{error}. The old version could not be put back ({e}); it is still at {}",
            backup.display()
        )),
    }
}

/// The folder being updated and every other one recorded from the same asset, which the install writes over too.
fn replaced_folders(addons: &Path, folder: &str, asset_id: &str, sources: &HashMap<String, AddonSource>) -> Vec<String> {
    let mut folders = vec![folder.to_string()];
    folders.extend(
        sources
            .iter()
            .filter(|(name, source)| name.as_str() != folder && source.asset_id == asset_id && addons.join(name).is_dir())
            .map(|(name, _)| name.clone()),
    );
    folders
}

fn backup_path(addons: &Path, folder: &str) -> PathBuf {
    addons.join(format!(".{folder}.godothub-update"))
}

fn move_aside(addons: &Path, folders: &[String]) -> Result<(), String> {
    if let Some(folder) = folders.iter().find(|folder| backup_path(addons, folder).exists()) {
        return Err(format!(
            "A previous update of this addon was interrupted. Its old version is still in addons/.{folder}.godothub-update; restore or remove that folder first"
        ));
    }
    for (moved, folder) in folders.iter().enumerate() {
        if let Err(e) = fs::rename(addons.join(folder), backup_path(addons, folder)) {
            for folder in &folders[..moved] {
                let _ = restore(&backup_path(addons, folder), &addons.join(folder));
            }
            return Err(format!("Could not move the old addon aside: {e}"));
        }
    }
    Ok(())
}

/// Sends the replaced copy of an addon to the Recycle Bin. When that fails it stays on disk,
/// renamed so that it does not count as an interrupted update.
fn discard_backup(backup: &Path, recycle: impl Fn(&Path) -> Result<(), String>) {
    let Err(error) = recycle(backup) else {
        return;
    };
    let name = backup.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let kept = backup.with_file_name(format!("{}-old-{}", name.trim_end_matches("-update"), uuid::Uuid::new_v4().simple()));
    let kept = if fs::rename(backup, &kept).is_ok() { kept } else { backup.to_path_buf() };
    eprintln!("Old addon files kept at {}: {error}", kept.display());
}

/// Discards the old copy of each folder the download replaced and puts the others back.
fn settle_backups(addons: &Path, folders: &[String], downloaded: &[String], discard: impl Fn(&Path)) -> Result<(), (String, PathBuf)> {
    let mut result = Ok(());
    for folder in folders {
        let (backup, target) = (backup_path(addons, folder), addons.join(folder));
        if downloaded.contains(folder) && target.is_dir() {
            discard(&backup);
        } else if let Err(e) = restore(&backup, &target) {
            result = Err((e, backup));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semantic_versions() {
        assert_eq!(is_newer("1.10.0", "1.9.2"), Some(true));
        assert_eq!(is_newer("v2.0", "2.0.0"), Some(false));
        assert_eq!(is_newer("1.0.0", "1.0.1"), Some(false));
        assert_eq!(is_newer("beta", "1.0"), None);
    }

    #[test]
    fn names_match_ignoring_case_and_punctuation() {
        assert_eq!(normalize("Dialogue Manager"), normalize("dialogue_manager"));
        assert_ne!(normalize("Dialogue Manager 3"), normalize("Dialogue Manager"));
    }

    #[test]
    fn inventory_reads_plugin_cfg_and_enabled_state() {
        let root = std::env::temp_dir().join(format!("godothub-addons-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("addons/cool_tool")).unwrap();
        fs::create_dir_all(root.join("addons/library")).unwrap();
        fs::write(
            root.join("addons/cool_tool/plugin.cfg"),
            "[plugin]\n\nname=\"Cool Tool\"\nauthor=\"Ann\"\nversion=\"1.2.0\"\nscript=\"plugin.gd\"\n",
        )
        .unwrap();
        fs::write(
            root.join("project.godot"),
            "[editor_plugins]\n\nenabled=PackedStringArray(\"res://addons/cool_tool/plugin.cfg\")\n",
        )
        .unwrap();
        let addons = inventory(&root, &HashMap::new());
        assert_eq!(addons.len(), 2);
        let cool = addons.iter().find(|a| a.folder == "cool_tool").unwrap();
        assert_eq!(cool.name, "Cool Tool");
        assert_eq!(cool.version, "1.2.0");
        assert!(cool.enabled && cool.has_plugin);
        let library = addons.iter().find(|a| a.folder == "library").unwrap();
        assert!(!library.has_plugin && !library.enabled);
        let _ = fs::remove_dir_all(&root);
    }

    struct Silent;

    impl crate::EventSink for Silent {
        fn emit(&self, _event: &str, _payload: &serde_json::value::RawValue) {}
    }

    impl crate::Host for Silent {
        fn show_main_window(&self) {}
        fn hide_main_window(&self) {}
        fn exit(&self, _code: i32) {}
        fn refresh_menus(&self) {}
    }

    /// Knows "Cool Tool" (asset 7) and asset 9; searching "Offline" fails and asset 8 cannot be fetched.
    #[derive(Default)]
    struct FakeLibrary {
        searches: std::sync::Mutex<Vec<String>>,
        fetches: std::sync::Mutex<Vec<String>>,
    }

    impl Library for FakeLibrary {
        async fn find(&self, name: &str, _godot: Option<&str>) -> Result<Option<String>, ()> {
            self.searches.lock().unwrap().push(name.to_string());
            match name {
                "Offline" => Err(()),
                "Cool Tool" => Ok(Some("7".into())),
                _ => Ok(None),
            }
        }

        async fn detail(&self, asset_id: &str) -> Option<AssetDetail> {
            self.fetches.lock().unwrap().push(asset_id.to_string());
            let (version_string, version) = match asset_id {
                "7" => ("2.0", 4),
                "9" => ("3.0", 2),
                _ => return None,
            };
            Some(AssetDetail {
                asset_id: asset_id.into(),
                title: format!("Asset {asset_id}"),
                version_string: version_string.into(),
                version: version.into(),
                ..Default::default()
            })
        }
    }

    fn addon(root: &Path, project: &str, folder: &str, name: &str, version: &str) {
        let dir = root.join(project).join("addons").join(folder);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("plugin.cfg"), format!("[plugin]\nname=\"{name}\"\nversion=\"{version}\"\n")).unwrap();
    }

    fn source(asset_id: &str, revision: u64) -> AddonSource {
        AddonSource {
            asset_id: asset_id.into(),
            title: String::new(),
            revision: Some(revision),
            version: "1.0".into(),
            plugin_version: None,
        }
    }

    #[test]
    fn a_folder_changed_outside_golem_is_judged_by_what_is_there() {
        let detail = AssetDetail {
            version_string: "2.0".into(),
            version: 4.into(),
            ..Default::default()
        };
        let recorded = |revision| AddonSource {
            plugin_version: Some("2.0".into()),
            ..source("7", revision)
        };
        assert_eq!(newer_release(&detail, Some(&recorded(4)), "1.0"), Some(true));
        assert_eq!(newer_release(&detail, Some(&recorded(1)), "3.0"), Some(false));
        assert_eq!(newer_release(&detail, Some(&recorded(4)), "nightly"), None);
        assert_eq!(newer_release(&detail, Some(&recorded(1)), "2.0"), Some(true));
        assert_eq!(is_newer("2.0-beta3", "2.0-beta1"), None);
        assert_eq!(is_newer("2.0", "2.0-beta"), None);
    }

    #[test]
    fn every_folder_of_an_asset_is_backed_up_and_kept_unless_replaced() {
        let root = std::env::temp_dir().join(format!("godothub-addon-siblings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for folder in ["core", "extra", "other"] {
            addon(&root, "game", folder, folder, "1.0");
        }
        let addons = root.join("game/addons");
        let sources: HashMap<String, AddonSource> =
            [("core", "7"), ("extra", "7"), ("other", "9"), ("deleted", "7")].into_iter().map(|(f, id)| (f.to_string(), source(id, 1))).collect();
        let folders = replaced_folders(&addons, "core", "7", &sources);
        assert_eq!(folders, ["core", "extra"]);

        move_aside(&addons, &folders).unwrap();
        assert!(!addons.join("core").exists() && !addons.join("extra").exists() && addons.join("other").is_dir());
        assert!(move_aside(&addons, &folders).unwrap_err().contains("interrupted"));

        fs::create_dir_all(addons.join("core")).unwrap();
        settle_backups(&addons, &folders, &["core".to_string()], |backup| fs::remove_dir_all(backup).unwrap()).unwrap();
        assert!(!addons.join("core/plugin.cfg").exists(), "the replaced folder keeps the download");
        assert!(addons.join("extra/plugin.cfg").is_file(), "a folder the download lacks comes back");
        assert!(!backup_path(&addons, "core").exists() && !backup_path(&addons, "extra").exists());
        let _ = fs::remove_dir_all(&root);
    }

    fn newer(t: &crate::test_support::TestApp, url: &str, files: &[(&str, &str)]) -> Option<AssetDetail> {
        t.archive(url, files);
        Some(AssetDetail {
            asset_id: "7".into(),
            title: "Tool".into(),
            download_url: Some(url.into()),
            ..Default::default()
        })
    }

    async fn update(t: &crate::test_support::TestApp, detail: Option<AssetDetail>) -> Result<Vec<String>, String> {
        update_addon_from(t.app.clone(), "game".into(), "tool".into(), "7".into(), detail).await
    }

    fn read(path: PathBuf) -> String {
        fs::read_to_string(path).unwrap_or_else(|_| "<missing>".into())
    }

    #[tokio::test]
    async fn an_update_without_the_addon_changes_nothing() {
        let t = crate::test_support::TestApp::new();
        let dir = t.project("game", &[("addons/tool/tool.gd", "old")]);
        let detail = newer(&t, "https://assets.test/renamed.zip", &[("addons/renamed/tool.gd", "new"), ("loose.txt", "new")]);
        let error = update(&t, detail).await.unwrap_err();
        assert_eq!(error, "The new download does not contain addons/tool. The old version of the addon was kept");
        assert_eq!(read(dir.join("addons/tool/tool.gd")), "old");
        assert!(!dir.join("loose.txt").exists(), "a file from the rejected download stayed");
        assert!(!dir.join("addons/renamed").exists(), "a folder from the rejected download stayed");
    }

    #[tokio::test]
    async fn an_update_that_fails_part_way_changes_nothing() {
        let t = crate::test_support::TestApp::new();
        let dir = t.project("game", &[("addons/tool/tool.gd", "old"), ("zz", "mine")]);
        let detail = newer(&t, "https://assets.test/broken.zip", &[("addons/tool/tool.gd", "new"), ("aa.txt", "new"), ("zz/inner.txt", "new")]);
        let error = update(&t, detail).await.unwrap_err();
        assert!(error.starts_with("Could not install zz"), "{error}");
        assert!(error.ends_with("The old version of the addon was kept"), "{error}");
        assert_eq!(read(dir.join("addons/tool/tool.gd")), "old");
        assert!(!dir.join("aa.txt").exists(), "a file written before the failure is still there");
    }

    #[tokio::test]
    async fn an_update_replaces_the_addon_and_keeps_the_projects_other_files() {
        let t = crate::test_support::TestApp::new();
        let dir = t.project("game", &[("addons/tool/tool.gd", "old"), ("demo/demo.gd", "mine")]);
        let detail = newer(&t, "https://assets.test/next.zip", &[("addons/tool/tool.gd", "new"), ("demo/demo.gd", "new")]);
        assert_eq!(update(&t, detail).await.unwrap(), ["demo/demo.gd"]);
        assert_eq!(read(dir.join("addons/tool/tool.gd")), "new");
        assert_eq!(read(dir.join("demo/demo.gd")), "mine");
    }

    #[test]
    fn an_old_addon_that_cannot_be_recycled_is_kept() {
        let t = crate::test_support::TestApp::new();
        let dir = t.project("game", &[("addons/tool/tool.gd", "old")]);
        let addons = dir.join("addons");
        let folders = vec!["tool".to_string()];
        move_aside(&addons, &folders).unwrap();
        discard_backup(&backup_path(&addons, "tool"), |_| Err("no Recycle Bin here".into()));
        let kept: Vec<_> = fs::read_dir(&addons).unwrap().flatten().filter(|e| e.path().join("tool.gd").is_file()).collect();
        assert_eq!(kept.len(), 1, "the old addon was deleted");
        assert!(kept[0].file_name().to_string_lossy().starts_with('.'), "the kept copy must not look like an addon");
        fs::create_dir_all(addons.join("tool")).unwrap();
        move_aside(&addons, &folders).expect("the kept copy must not block the next update");
    }

    #[tokio::test]
    async fn store_addons_are_not_looked_up_in_the_library() {
        let t = crate::test_support::TestApp::new();
        let dir = t.project("game", &[("addons/tool/plugin.cfg", "[plugin]\nname=\"Cool Tool\"\nversion=\"1.0\"\n")]);
        let mut sources = AddonSources::default();
        sources.projects.entry(project_key(&dir)).or_default().insert("tool".into(), source("store:pub/tool", 1));
        crate::persist::update_json::<AddonSources, _>(&sources_path(&t.app).unwrap(), |file| *file = sources).unwrap();
        let library = FakeLibrary::default();
        let checks = check_projects(scan_projects(&t.app), &library).await;
        assert_eq!(checks[0].addons[0].status, "unknown");
        assert_eq!(checks[0].addons[0].asset_id, None);
        assert_eq!(inventory(&dir, &sources_for(&t.app, &dir))[0].asset_id, None, "a store install is not from the library");
        assert!(library.searches.lock().unwrap().is_empty());
        assert!(library.fetches.lock().unwrap().is_empty());
    }


    #[tokio::test]
    async fn checks_every_project_asking_once_per_addon() {
        let root = std::env::temp_dir().join(format!("godothub-addon-check-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for project in ["one", "two"] {
            addon(&root, project, "cool_tool", "Cool Tool", "1.0");
            addon(&root, project, "tracked", "Tracked", "1.0");
        }
        addon(&root, "one", "mine", "Home Made", "1.0");
        addon(&root, "one", "offline", "Offline", "1.0");
        addon(&root, "one", "gone", "Gone", "1.0");
        addon(&root, "two", "odd", "Cool Tool", "nightly");
        addon(&root, "two", "latest", "Latest", "3.0");
        fs::create_dir_all(root.join("bare")).unwrap();

        let data = root.join("data");
        let app = AppHandle::new(
            crate::Paths::at(data.clone(), data.clone(), root.join("cache")),
            std::sync::Arc::new(Silent),
            std::sync::Arc::new(Silent),
        );
        let projects: Vec<crate::models::Project> = ["missing", "one", "two", "bare"]
            .iter()
            .map(|id| {
                serde_json::from_value(serde_json::json!({
                    "id": id, "name": id, "path": root.join(id), "godot_version": "4.3",
                    "created_at": "", "pinned": false, "sort_order": 0,
                }))
                .unwrap()
            })
            .collect();
        crate::projects::write_projects_to(&crate::workspace::active_workspace_dir(&app), &projects).unwrap();
        let mut sources = AddonSources::default();
        for (project, folder, record) in [
            ("one", "tracked", source("9", 1)),
            ("one", "gone", source("8", 1)),
            ("two", "tracked", source("9", 1)),
            ("two", "latest", source("9", 2)),
        ] {
            sources.projects.entry(project_key(&root.join(project))).or_default().insert(folder.into(), record);
        }
        crate::persist::update_json::<AddonSources, _>(&sources_path(&app).unwrap(), |file| *file = sources).unwrap();

        let library = FakeLibrary::default();
        let checks = check_projects(scan_projects(&app), &library).await;

        let ids: Vec<&str> = checks.iter().map(|c| c.project_id.as_str()).collect();
        assert_eq!(ids, ["missing", "one", "two"]);
        assert!(checks[0].error.is_some() && checks[0].addons.is_empty());
        let status = |project: usize, folder: &str| {
            let row = checks[project].addons.iter().find(|a| a.folder == folder).unwrap();
            (row.status.clone(), row.matched_by.clone())
        };
        let expect = |status: &str, by: &str| (status.to_string(), by.to_string());
        assert_eq!(status(1, "cool_tool"), expect("update", "name"));
        assert_eq!(status(1, "tracked"), expect("update", "install"));
        assert_eq!(status(1, "mine"), expect("unknown", ""));
        assert_eq!(status(1, "offline"), expect("failed", ""));
        assert_eq!(status(1, "gone"), expect("failed", "install"));
        assert_eq!(status(2, "odd"), expect("uncomparable", "name"));
        assert_eq!(status(2, "latest"), expect("current", "install"));

        let sorted = |log: &std::sync::Mutex<Vec<String>>| {
            let mut items = log.lock().unwrap().clone();
            items.sort();
            items
        };
        assert_eq!(sorted(&library.searches), ["Cool Tool", "Home Made", "Offline"]);
        assert_eq!(sorted(&library.fetches), ["7", "8", "9"]);
        let _ = fs::remove_dir_all(&root);
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct AssetInstallation {
    pub asset_id: String,
    pub project_id: String,
    pub project_name: String,
    pub folder: String,
    pub version: String,
    pub revision: Option<u64>,
}

pub fn list_asset_installations(app: &AppHandle) -> Vec<AssetInstallation> {
    let Some(path) = sources_path(app) else {
        return vec![];
    };
    let sources = crate::persist::load_json::<AddonSources>(&path).value.projects;
    if sources.is_empty() {
        return vec![];
    }
    let mut out = Vec::new();
    for project in crate::projects::read_projects(app) {
        let dir = PathBuf::from(&project.path);
        if !dir.join("project.godot").is_file() {
            continue;
        }
        let Some(entries) = sources.get(&project_key(&dir)) else {
            continue;
        };
        for (folder, source) in entries {
            if !dir.join("addons").join(folder).is_dir() {
                continue;
            }
            out.push(AssetInstallation {
                asset_id: source.asset_id.clone(),
                project_id: project.id.clone(),
                project_name: project.name.clone(),
                folder: folder.clone(),
                version: source.version.clone(),
                revision: source.revision,
            });
        }
    }
    out.sort_by(|a, b| a.asset_id.cmp(&b.asset_id).then_with(|| a.project_name.cmp(&b.project_name)));
    out
}
