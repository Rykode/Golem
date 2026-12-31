use crate::models::*;
pub(crate) use crate::template_files::{copy_dir, mirror_dir, remove_dir_force};
use crate::projects::same_path;
use crate::template_files::delete_dir_best_effort;
use std::fs;
use std::path::{Path, PathBuf};
use crate::AppHandle;
use uuid::Uuid;

fn templates_root(app: &AppHandle) -> PathBuf {
    let dir = crate::workspace::active_workspace_dir(app).join("templates");
    if !dir.exists() {
        let _ = fs::create_dir_all(&dir);
    }
    dir
}

/// Ids come from the UI; one with a separator, a drive or `..` must not leave the templates folder.
pub(crate) fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id != "."
        && id != ".."
        && !id.chars().any(|c| matches!(c, '/' | '\\' | ':') || (c as u32) < 32)
}

pub(crate) fn template_dir(app: &AppHandle, id: &str) -> PathBuf {
    if !is_safe_id(id) {
        return templates_root(app).join("_invalid_id_");
    }
    templates_root(app).join(id)
}

pub(crate) fn sanitize_folder_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if (c as u32) < 32 => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
    let result = if trimmed.is_empty() {
        "Template".to_string()
    } else {
        trimmed
    };
    if result.starts_with('.') || is_reserved_windows_name(&result) {
        format!("_{result}")
    } else {
        result
    }
}

fn is_reserved_windows_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$") {
        return true;
    }
    for prefix in ["COM", "LPT"] {
        if let Some(rest) = upper.strip_prefix(prefix) {
            if rest.len() == 1
                && rest
                    .chars()
                    .next()
                    .map(|c| c.is_ascii_digit())
                    .unwrap_or(false)
            {
                return true;
            }
        }
    }
    false
}

fn configured_scan_dir(app: &AppHandle) -> Option<PathBuf> {
    let settings = crate::settings::read_settings(app);
    settings
        .template_scan_dir
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .and_then(|p| p.canonicalize().ok())
}

fn unique_folder_name(scan_dir: &Path, base: &str) -> String {
    let mut name = base.to_string();
    let mut n = 2;
    while scan_dir.join(&name).exists() {
        name = format!("{base} ({n})");
        n += 1;
    }
    name
}

/// The old copy of a replaced template, left behind only when it could not be recycled.
pub(crate) fn is_replaced_copy(dir: &Path) -> bool {
    dir.file_name().is_some_and(|n| {
        let n = n.to_string_lossy();
        n.starts_with('.') && n.contains(".previous-")
    })
}

fn content_of(root: &Path, dir: &Path, out: &mut std::collections::BTreeMap<PathBuf, Vec<u8>>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let (path, name) = (entry.path(), entry.file_name());
        if crate::project_metadata::is_metadata_entry(&name)
            || [".godot", ".git", "node_modules"].iter().any(|skip| name == *skip)
            || (dir == root && name == "template.json")
        {
            continue;
        }
        if !path.is_dir() {
            out.insert(path.strip_prefix(root).unwrap_or(&path).to_path_buf(), fs::read(&path)?);
        } else if !entry.file_type()?.is_symlink() {
            content_of(root, &path, out)?;
        }
    }
    Ok(())
}

/// Whether two template folders hold the same files, leaving out what a copy never carries over.
pub(crate) fn same_content(a: &Path, b: &Path) -> bool {
    let read = |root: &Path| {
        let mut out = std::collections::BTreeMap::new();
        content_of(root, root, &mut out).map(|()| out)
    };
    matches!((read(a), read(b)), (Ok(a), Ok(b)) if a == b)
}

pub(crate) fn read_template_json(dir: &Path) -> Option<ProjectTemplate> {
    let file = dir.join("template.json");
    if !file.exists() {
        return None;
    }
    serde_json::from_str(&fs::read_to_string(&file).ok()?).ok()
}

pub(crate) fn write_template_json(dir: &Path, template: &ProjectTemplate) -> Result<(), String> {
    fs::write(
        dir.join("template.json"),
        serde_json::to_string_pretty(template).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

pub(crate) fn install_downloaded_asset(
    app: &AppHandle,
    name: String,
    description: String,
    godot_version: String,
    src: &Path,
    source: Option<(String, String, Option<u64>)>,
) -> Result<ProjectTemplate, String> {
    if !src.join("project.godot").is_file() {
        return Err("Downloaded asset does not contain a project.godot file".into());
    }
    let id = Uuid::new_v4().to_string();
    let dst = template_dir(app, &id);

    copy_dir(src, &dst, &[".godot", ".git", "node_modules"])?;

    let mut template = ProjectTemplate {
        id: id.clone(),
        name,
        description,
        godot_version,
        created_at: chrono::Utc::now().to_rfc3339(),
        source_project_id: None,
        source_path: None,
        path: dst.to_string_lossy().to_string(),
        keep_name: true,
        source_asset_id: source.as_ref().map(|s| s.0.clone()),
        source_asset_version: source.as_ref().map(|s| s.1.clone()),
        source_asset_revision: source.and_then(|s| s.2),
    };

    write_template_json(&dst, &template)?;

    if let Some(scan_dir) = configured_scan_dir(app) {
        let folder_name = unique_folder_name(&scan_dir, &sanitize_folder_name(&template.name));
        let scan_copy = scan_dir.join(&folder_name);
        if fs::create_dir_all(&scan_copy).is_ok()
            && copy_dir(src, &scan_copy, &[".godot", ".git", "node_modules"]).is_ok()
        {
            let source_path = scan_dir.join(&folder_name).to_string_lossy().to_string();
            template.source_path = Some(source_path);
            if write_template_json(&scan_copy, &template).is_ok() {
                let _ = write_template_json(&dst, &template);
            } else {
                let _ = fs::remove_dir_all(&scan_copy);
                template.source_path = None;
                let _ = write_template_json(&dst, &template);
            }
        } else {
            let _ = fs::remove_dir_all(&scan_copy);
        }
    }

    Ok(template)
}

pub async fn list_templates(app: AppHandle) -> Result<Vec<ProjectTemplate>, String> {
    tokio::task::spawn_blocking(move || read_templates(&app))
        .await
        .map_err(|e| e.to_string())
}

pub(crate) fn read_templates(app: &AppHandle) -> Vec<ProjectTemplate> {
    let mut templates: Vec<ProjectTemplate> = Vec::new();

    let root = templates_root(app);
    if !root.exists() {
        return templates;
    }
    let mut entries: Vec<_> = match fs::read_dir(&root) {
        Ok(e) => e.filter_map(|e| e.ok()).collect(),
        Err(_) => return templates,
    };
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() && !is_replaced_copy(&path) {
            if let Some(mut t) = read_template_json(&path) {
                if let Err(error) = crate::template_files::remove_identity_files(&path) {
                    eprintln!("Could not remove legacy template identity: {error}");
                }
                let folder_name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                if t.id != folder_name {
                    t.id = folder_name.clone();
                    t.path = path.to_string_lossy().to_string();
                    let _ = write_template_json(&path, &t);
                }
                t.path = path.to_string_lossy().to_string();
                templates.push(t);
            }
        }
    }
    templates
}

pub(crate) fn consolidate_legacy_templates(app: &AppHandle) {
    let base = app.path().app_data_dir().expect("no app data dir");
    let legacy = base.join("templates");

    if legacy.is_dir() {
        let workspace_root = templates_root(app);
        let mut migrated = Vec::new();
        let mut failed = false;
        if let Ok(entries) = fs::read_dir(&legacy) {
            for entry in entries {
                let Ok(entry) = entry else {
                    failed = true;
                    continue;
                };
                let src = entry.path();
                if !src.is_dir() {
                    continue;
                }
                if !src.join("template.json").is_file() {
                    failed = true;
                    continue;
                }
                let id = read_template_json(&src).map(|t| t.id).unwrap_or_else(|| {
                    src.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default()
                });
                let dst = workspace_root.join(&id);
                // Something is there already: a copy of this one, a half-made one, or another
                // template with the same id. Only the first makes the legacy folder spare.
                if is_safe_id(&id) && dst.exists() {
                    if same_content(&src, &dst) {
                        migrated.push(src);
                    } else {
                        failed = true;
                    }
                    continue;
                }
                // Copied aside first, so a half-made copy is never mistaken for a migrated one.
                let staging = workspace_root.join(format!(".{id}.migrating"));
                let copied = is_safe_id(&id)
                    && copy_dir(&src, &staging, &[]).is_ok()
                    && fs::rename(&staging, &dst).is_ok();
                if !copied {
                    let _ = remove_dir_force(&staging);
                    failed = true;
                    continue;
                }
                if let Some(mut t) = read_template_json(&dst) {
                    t.path = dst.to_string_lossy().to_string();
                    let _ = write_template_json(&dst, &t);
                }
                migrated.push(src);
            }
        } else {
            failed = true;
        }
        if failed {
            // The legacy folder stays for what could not be copied. The ones that were copied go,
            // or deleting such a template later would let the next start bring it back.
            for src in migrated {
                let _ = delete_dir_best_effort(&src);
            }
        } else {
            let _ = delete_dir_best_effort(&legacy);
        }
    }

    for t in read_all_templates(app) {
        let dir = template_dir(app, &t.id);
        let actual = dir.to_string_lossy().to_string();
        if t.path != actual {
            let mut fixed = t;
            fixed.path = actual;
            let _ = write_template_json(&dir, &fixed);
        }
    }
}

pub async fn save_project_as_template(
    app: AppHandle,
    project_id: String,
    name: String,
    description: String,
) -> Result<ProjectTemplate, String> {
    let trimmed = name.trim().to_string();
    if trimmed.is_empty() {
        return Err("Template name can't be empty".into());
    }

    let projects = crate::projects::read_projects(&app);
    let project = projects
        .iter()
        .find(|p| p.id == project_id)
        .ok_or("Project not found")?;

    let src = PathBuf::from(&project.path);
    if !src.exists() {
        return Err("Project folder no longer exists on disk".into());
    }

    let id = Uuid::new_v4().to_string();
    let dst = template_dir(&app, &id);

    copy_dir(&src, &dst, &[".godot", ".git", "node_modules"])?;

    let mut template = ProjectTemplate {
        id: id.clone(),
        name: trimmed,
        description,
        godot_version: project.godot_version.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
        source_project_id: Some(project_id),
        source_path: None,
        path: dst.to_string_lossy().to_string(),
        keep_name: false,
        source_asset_id: None,
        source_asset_version: None,
        source_asset_revision: None,
    };

    write_template_json(&dst, &template)?;

    if let Some(scan_dir) = configured_scan_dir(&app) {
        let folder_name = unique_folder_name(&scan_dir, &sanitize_folder_name(&template.name));
        let scan_copy = scan_dir.join(&folder_name);
        if fs::create_dir_all(&scan_copy).is_ok()
            && copy_dir(&src, &scan_copy, &[".godot", ".git", "node_modules"]).is_ok()
        {
            let source_path = scan_dir.join(&folder_name).to_string_lossy().to_string();
            template.source_path = Some(source_path);
            if write_template_json(&scan_copy, &template).is_ok() {
                let _ = write_template_json(&dst, &template);
            } else {
                let _ = fs::remove_dir_all(&scan_copy);
                template.source_path = None;
                let _ = write_template_json(&dst, &template);
            }
        } else {
            let _ = fs::remove_dir_all(&scan_copy);
        }
    }

    Ok(template)
}

fn find_template_dir_by_id(app: &AppHandle, id: &str) -> Option<PathBuf> {
    let root = templates_root(app);
    if !root.exists() {
        return None;
    }
    if let Ok(entries) = fs::read_dir(&root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && !is_replaced_copy(&path) {
                if let Some(t) = read_template_json(&path) {
                    if t.id == id {
                        return Some(path);
                    }
                }
            }
        }
    }
    None
}

pub(crate) fn resolve_template_dir(app: &AppHandle, id: &str) -> Option<PathBuf> {
    let dir = template_dir(app, id);
    if dir.exists() {
        Some(dir)
    } else {
        find_template_dir_by_id(app, id)
    }
}

fn dismissed_file(app: &AppHandle) -> PathBuf {
    crate::workspace::active_workspace_dir(app).join("dismissed_templates.json")
}

fn read_dismissed_sources(app: &AppHandle) -> Vec<String> {
    crate::persist::read_json(&dismissed_file(app))
}

fn write_dismissed_sources(app: &AppHandle, sources: &[String]) -> Result<(), String> {
    crate::persist::write_json(&dismissed_file(app), &sources).map_err(|e| e.to_string())
}

pub async fn delete_template(app: AppHandle, template_id: String) -> Result<(), String> {
    let dir = resolve_template_dir(&app, &template_id).ok_or("Template not found")?;

    // The folder the template came from is the user's and is never touched. It is remembered, so
    // the next sync does not import it again.
    if let Some(source) = read_template_json(&dir).and_then(|t| t.source_path) {
        let mut dismissed = read_dismissed_sources(&app);
        // Both spellings: a sync lists the folder by its place in the scan folder, which for a
        // linked folder is not where the link leads.
        let resolved = fs::canonicalize(&source).map(|p| p.to_string_lossy().to_string()).ok();
        for path in std::iter::once(source).chain(resolved) {
            if !dismissed.iter().any(|d| same_path(d, &path)) {
                dismissed.push(path);
            }
        }
        write_dismissed_sources(&app, &dismissed)?;
    }

    if delete_dir_best_effort(&dir) {
        Ok(())
    } else {
        Err(format!(
            "Could not delete template folder: {}",
            dir.display()
        ))
    }
}

/// Removes the template and also sends the folder it came from to the system trash. Only a folder
/// directly inside the current template folder is touched, and it is never deleted permanently.
pub async fn delete_template_and_folder(app: AppHandle, template_id: String) -> Result<(), String> {
    let dir = resolve_template_dir(&app, &template_id).ok_or("Template not found")?;

    if let Some(source) = read_template_json(&dir).and_then(|t| t.source_path) {
        let source = PathBuf::from(source);
        // symlink_metadata, so a link whose target is gone still counts as there.
        if let Ok(meta) = fs::symlink_metadata(&source) {
            let inside = configured_scan_dir(&app).is_some_and(|scan| {
                source.file_name().is_some()
                    && source.parent().and_then(|p| p.canonicalize().ok()).is_some_and(|parent| {
                        same_path(&parent.to_string_lossy(), &scan.to_string_lossy())
                    })
            });
            if !inside {
                return Err(format!(
                    "{} is not in your template folder, so nothing was deleted",
                    source.display()
                ));
            }
            if meta.file_type().is_symlink() {
                // Only the link: what it points to lives somewhere else.
                remove_link(&source).map_err(|e| format!("Could not remove the link: {e}"))?;
            } else {
                trash::delete_all([&source])
                    .map_err(|e| format!("Could not move {} to the system trash: {e}", source.display()))?;
            }
        }
    }

    if delete_dir_best_effort(&dir) {
        Ok(())
    } else {
        Err(format!("Could not delete template folder: {}", dir.display()))
    }
}

fn remove_link(path: &Path) -> std::io::Result<()> {
    // A folder link is removed as a folder on Windows and as a file elsewhere.
    if cfg!(windows) {
        fs::remove_dir(path).or_else(|_| fs::remove_file(path))
    } else {
        fs::remove_file(path)
    }
}

pub async fn get_template_preview(
    app: AppHandle,
    template_id: String,
) -> Result<Vec<TemplateFileEntry>, String> {
    tokio::task::spawn_blocking(move || {
        let dir = resolve_template_dir(&app, &template_id).ok_or("Template not found")?;
        let mut entries = Vec::new();
        list_files_recursive(&dir, &dir, &mut entries)?;
        Ok(entries)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn list_files_recursive(
    base: &Path,
    dir: &Path,
    entries: &mut Vec<TemplateFileEntry>,
) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let name = entry.file_name();
        if name == "template.json" || crate::project_metadata::is_metadata_entry(&name) {
            continue;
        }
        let rel = path
            .strip_prefix(base)
            .map_err(|_| "Path error".to_string())?;
        let rel_str = rel.to_string_lossy().replace("\\", "/");

        // file_type() does not follow links, so a link to a parent folder cannot loop.
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            entries.push(TemplateFileEntry {
                path: rel_str.clone() + "/",
                is_dir: true,
                size: 0,
            });
            list_files_recursive(base, &path, entries)?;
        } else {
            let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            entries.push(TemplateFileEntry {
                path: rel_str,
                is_dir: false,
                size,
            });
        }
    }
    Ok(())
}

fn read_all_templates(app: &AppHandle) -> Vec<ProjectTemplate> {
    let root = templates_root(app);
    let mut result = Vec::new();
    if !root.exists() {
        return result;
    }
    if let Ok(entries) = fs::read_dir(&root) {
        for entry in entries.flatten() {
            if entry.path().is_dir() && !is_replaced_copy(&entry.path()) {
                if let Some(t) = read_template_json(&entry.path()) {
                    result.push(t);
                }
            }
        }
    }
    result
}

fn delete_template_dir(app: &AppHandle, id: &str) {
    let dir = template_dir(app, id);
    let _ = delete_dir_best_effort(&dir);
}

pub async fn sync_templates_with_scan_dir(app: AppHandle) -> Result<TemplateSyncResult, String> {
    tokio::task::spawn_blocking(move || sync_templates_with_scan_dir_blocking(&app))
        .await
        .map_err(|e| e.to_string())?
}

pub fn sync_templates_with_scan_dir_blocking(app: &AppHandle) -> Result<TemplateSyncResult, String> {
    let settings = crate::settings::read_settings(app);
    let scan_dir = match &settings.template_scan_dir {
        Some(d) if !d.trim().is_empty() => PathBuf::from(d.trim()),
        _ => {
            return Err(
                "No template scan directory configured. Set one in Settings → Storage.".into(),
            )
        }
    };

    if !scan_dir.exists() {
        return Err(format!(
            "Template scan directory does not exist: {}",
            scan_dir.display()
        ));
    }

    let scan_dir_canon = scan_dir.canonicalize().unwrap_or(scan_dir.clone());
    let mut source_to_folder: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    if let Ok(entries) = fs::read_dir(&scan_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = match entry.file_name().to_str() {
                Some(n) if !n.starts_with('.') => n.to_string(),
                _ => continue,
            };
            let full = scan_dir_canon.join(&name).to_string_lossy().to_string();
            source_to_folder.insert(full, name);
        }
    }

    let existing = read_all_templates(app);

    // Folders of deleted templates are left out. Removing one, or adding a template that uses it,
    // lifts that.
    let mut dismissed = read_dismissed_sources(app);
    let dismissed_count = dismissed.len();
    // An empty scan folder is more likely an unmounted drive, so nothing is forgotten then.
    let scan_is_empty = source_to_folder.is_empty();
    dismissed.retain(|d| {
        (scan_is_empty || Path::new(d).is_dir()) && !existing.iter().any(|t| t.source_path.as_deref().is_some_and(|s| same_path(s, d)))
    });
    if dismissed.len() != dismissed_count {
        write_dismissed_sources(app, &dismissed)?;
    }
    source_to_folder.retain(|path, _| !dismissed.iter().any(|d| same_path(d, path)));

    let name_to_path: std::collections::HashMap<String, String> = source_to_folder
        .iter()
        .map(|(path, name)| (name.clone(), path.clone()))
        .collect();

    let mut updated_names: Vec<String> = Vec::new();
    let mut removed_names: Vec<String> = Vec::new();
    let mut imported: Vec<ProjectTemplate> = Vec::new();

    for mut t in existing {
        if t.source_path.is_none() {
            if let Some(scan_dir) = configured_scan_dir(app) {
                let src_dir = template_dir(app, &t.id);
                let folder_name = unique_folder_name(&scan_dir, &sanitize_folder_name(&t.name));
                let scan_copy = scan_dir.join(&folder_name);
                if fs::create_dir_all(&scan_copy).is_ok()
                    && copy_dir(&src_dir, &scan_copy, &[".godot", ".git", "node_modules"]).is_ok()
                {
                    if t.source_project_id.is_none() {
                        t.keep_name = true;
                    }
                    let source_path = scan_dir.join(&folder_name).to_string_lossy().to_string();
                    t.source_path = Some(source_path);
                    if write_template_json(&scan_copy, &t).is_ok() {
                        let _ = write_template_json(&src_dir, &t);
                        updated_names.push(format!("{} (moved to folder)", t.name));
                    } else {
                        let _ = fs::remove_dir_all(&scan_copy);
                        t.source_path = None;
                    }
                } else {
                    let _ = fs::remove_dir_all(&scan_copy);
                }
            }
            continue;
        }

        let src_path = t.source_path.as_ref().unwrap();

        if source_to_folder.contains_key(src_path) {
            let src = PathBuf::from(src_path);
            let dst = template_dir(app, &t.id);
            if let Err(e) = mirror_dir(&src, &dst, &[".godot", ".git", "node_modules"]) {
                eprintln!("Failed to update template '{}': {}", t.name, e);
                continue;
            }

            let _ = write_template_json(&dst, &t);

            if t.source_project_id.is_none() && !t.keep_name {
                if let Some(proj_name) =
                    crate::projects::resolve_project_name(&src.to_string_lossy())
                {
                    if proj_name != t.name {
                        t.name = proj_name;
                        let _ = write_template_json(&dst, &t);
                    }
                }
            }

            updated_names.push(t.name.clone());
        } else if !Path::new(src_path).exists() {
            let folder_name = Path::new(src_path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();

            if let Some(new_path) = name_to_path.get(&folder_name) {
                t.source_path = Some(new_path.clone());
                let src = PathBuf::from(new_path);
                let dst = template_dir(app, &t.id);

                if let Err(e) = mirror_dir(&src, &dst, &[".godot", ".git", "node_modules"]) {
                    eprintln!("Failed to update template '{}' after rename: {}", t.name, e);
                    continue;
                }

                if t.source_project_id.is_none() && !t.keep_name {
                    if let Some(proj_name) =
                        crate::projects::resolve_project_name(&src.to_string_lossy())
                    {
                        t.name = proj_name;
                    }
                }

                let _ = write_template_json(&dst, &t);
                updated_names.push(format!("{} (moved)", t.name));
            } else if source_to_folder.is_empty() {
                // An empty scan folder is more likely an unmounted drive than a deleted library.
                continue;
            } else if Path::new(src_path)
                .parent()
                .and_then(|p| p.canonicalize().ok())
                .is_some_and(|p| p == scan_dir_canon)
            {
                // Only a folder that was in this scan folder can have been removed from it. A
                // template from another computer or an earlier scan folder is kept.
                delete_template_dir(app, &t.id);
                removed_names.push(t.name.clone());
            }
        }
        // else: the source folder still exists but is not in this scan (the scan folder was
        // changed, or the drive or a sync client has not finished). The template is kept; deleting
        // it here lost descriptions, asset links and update links for a temporary condition.
    }

    let remaining = read_all_templates(app);
    let existing_sources: std::collections::HashSet<String> = remaining
        .iter()
        .filter_map(|t| t.source_path.clone())
        .collect();

    for (full_path, folder_name) in &source_to_folder {
        if existing_sources.contains(full_path) {
            continue;
        }

        let src = PathBuf::from(full_path);
        let id = Uuid::new_v4().to_string();
        let dst = template_dir(app, &id);

        if let Err(e) = copy_dir(&src, &dst, &[".godot", ".git", "node_modules"]) {
            eprintln!("Failed to import template '{}': {}", folder_name, e);
            continue;
        }

        let project_name = crate::projects::resolve_project_name(&src.to_string_lossy());

        let template = ProjectTemplate {
            id: id.clone(),
            name: project_name.unwrap_or_else(|| folder_name.clone()),
            description: format!("Imported from {}", folder_name),
            godot_version: String::new(),
            created_at: chrono::Utc::now().to_rfc3339(),
            source_project_id: None,
            source_path: Some(full_path.clone()),
            path: dst.to_string_lossy().to_string(),
            keep_name: false,
            source_asset_id: None,
            source_asset_version: None,
            source_asset_revision: None,
        };

        // Nothing is written into the user's folder.
        if write_template_json(&dst, &template).is_ok() {
            imported.push(template);
        }
    }

    Ok(TemplateSyncResult {
        imported,
        updated: updated_names,
        removed: removed_names,
    })
}

/// Puts a copy of `src` where `dir` is. The old folder is renamed aside and only deleted once the
/// new one is in place, so a locked file leaves it whole. The old one goes to the Recycle Bin, and
/// stays where it is when that fails.
fn swap_in(src: &Path, dir: &Path, template: &ProjectTemplate) -> Result<(), String> {
    // Dot-prefixed so the scan-folder watcher does not pick these copies up as templates.
    let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let staging = dir.with_file_name(format!(".{name}.updating"));
    let previous = dir.with_file_name(format!(".{name}.previous-{}", Uuid::new_v4()));
    let _ = remove_dir_force(&staging);
    let swapped = copy_dir(src, &staging, &[".godot", ".git", "node_modules"])
        .and_then(|()| write_template_json(&staging, template))
        .and_then(|()| {
            let had_old = dir.exists();
            if had_old {
                fs::rename(dir, &previous).map_err(|e| format!("Could not replace {}: {e}", dir.display()))?;
            }
            fs::rename(&staging, dir).map_err(|e| {
                if had_old {
                    let _ = fs::rename(&previous, dir);
                }
                e.to_string()
            })
        });
    if let Err(e) = swapped {
        let _ = remove_dir_force(&staging);
        return Err(e);
    }
    if previous.exists() {
        if let Err(e) = trash::delete_all([&previous]) {
            eprintln!("Old template files kept at {}: {e}", previous.display());
        }
    }
    Ok(())
}

/// Applies an asset that was just merged into a template's own folder to the template's
/// scan-folder copy too, so the next scan mirror does not prune it again.
pub(crate) fn merge_asset_into_scan_copy(
    template_dir: &Path,
    asset_root: &Path,
    merge: &mut crate::template_files::Merge,
) -> Result<(), String> {
    let Some(template) = read_template_json(template_dir) else {
        return Ok(());
    };
    match template.source_path.as_deref().map(PathBuf::from).filter(|p| p.is_dir()) {
        Some(scan_copy) => merge.add(asset_root, &scan_copy, &[]),
        None => Ok(()),
    }
}

/// Replaces a library template's files with a newer download, keeping its id,
/// name, description and category of use. The files are staged next to the
/// template and swapped in, so a failed copy never leaves it empty. The
/// scan-folder copy, when there is one, is refreshed too so the watcher does
/// not bring the old files back.
pub(crate) fn replace_template_files(
    app: &AppHandle,
    template_id: &str,
    src: &Path,
    version: String,
    revision: Option<u64>,
    godot_version: String,
) -> Result<ProjectTemplate, String> {
    if !src.join("project.godot").is_file() {
        return Err("Downloaded asset does not contain a project.godot file".into());
    }
    let mut template = read_templates(app)
        .into_iter()
        .find(|t| t.id == template_id)
        .ok_or("Template not found")?;
    template.source_asset_version = Some(version);
    template.source_asset_revision = revision;
    if !godot_version.is_empty() {
        template.godot_version = godot_version;
    }
    // The scan copy goes first: the next sync mirrors it over the library copy, so the library must
    // not be newer than it.
    if let Some(scan_copy) = template.source_path.as_deref().map(PathBuf::from).filter(|p| p.is_dir()) {
        swap_in(src, &scan_copy, &template)?;
    }
    swap_in(src, Path::new(&template.path), &template)?;
    Ok(template)
}

#[cfg(test)]
mod safety_tests {
    use super::*;
    use crate::test_support::TestApp;

    fn setup() -> (TestApp, PathBuf) {
        let t = TestApp::new();
        let scan = t.root.join("scan");
        fs::create_dir_all(&scan).unwrap();
        let mut s = crate::settings::read_settings(&t.app);
        s.template_scan_dir = Some(scan.to_string_lossy().into());
        crate::settings::write_settings(&t.app, &s).unwrap();
        (t, scan)
    }

    fn folder(parent: &Path, name: &str) -> PathBuf {
        let d = parent.join(name);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("main.gd"), name).unwrap();
        d
    }

    fn template(id: &str, source: Option<&Path>) -> ProjectTemplate {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": id, "description": "", "godot_version": "", "created_at": "", "path": "",
            "source_path": source.map(|p| p.to_string_lossy().to_string()),
        }))
        .unwrap()
    }

    fn stored(t: &TestApp, id: &str, source: &Path) -> PathBuf {
        let dir = template_dir(&t.app, id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("kept.gd"), "x").unwrap();
        let mut record = template(id, Some(source));
        record.path = dir.to_string_lossy().to_string();
        write_template_json(&dir, &record).unwrap();
        dir
    }

    fn download(t: &TestApp) -> PathBuf {
        let src = folder(&t.root, "download");
        fs::write(src.join("project.godot"), "[application]").unwrap();
        src
    }

    fn delete(t: &TestApp, id: &str) {
        tokio::runtime::Runtime::new().unwrap().block_on(delete_template(t.app.clone(), id.to_string())).unwrap();
    }

    fn delete_with_folder(t: &TestApp, id: &str) -> Result<(), String> {
        tokio::runtime::Runtime::new().unwrap().block_on(delete_template_and_folder(t.app.clone(), id.to_string()))
    }

    #[cfg(windows)]
    #[test]
    fn deleting_with_the_folder_recycles_both_and_a_new_one_imports() {
        let (t, scan) = setup();
        let tag = format!("gh-del-{}", Uuid::new_v4().simple());
        let mine = folder(&scan, &tag);
        let imported = sync_templates_with_scan_dir_blocking(&t.app).unwrap().imported;
        delete_with_folder(&t, &imported[0].id).unwrap();
        let binned = crate::test_support::binned_under(&tag).len();
        crate::test_support::purge_binned(&tag);
        assert!(!mine.exists(), "the folder is still there");
        assert!(read_templates(&t.app).is_empty());
        assert!(binned > 0, "the folder was not sent to the Recycle Bin");
        folder(&scan, &tag);
        assert_eq!(sync_templates_with_scan_dir_blocking(&t.app).unwrap().imported.len(), 1);
    }

    #[test]
    fn deleting_with_the_folder_refuses_a_folder_outside_the_template_folder() {
        let (t, scan) = setup();
        folder(&scan, "Mine");
        let imported = sync_templates_with_scan_dir_blocking(&t.app).unwrap().imported;
        let elsewhere = folder(&t.root, "elsewhere");
        let dir = resolve_template_dir(&t.app, &imported[0].id).unwrap();
        let mut record = read_template_json(&dir).unwrap();
        record.source_path = Some(elsewhere.to_string_lossy().to_string());
        write_template_json(&dir, &record).unwrap();
        assert!(delete_with_folder(&t, &imported[0].id).is_err());
        assert!(elsewhere.join("main.gd").is_file(), "an outside folder was deleted");
        assert_eq!(read_templates(&t.app).len(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn deleting_with_a_linked_folder_removes_the_link_only() {
        let (t, scan) = setup();
        let real = folder(&t.root, "real");
        let link = scan.join("Linked");
        let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&real).output().unwrap();
        assert!(made.status.success());
        let imported = sync_templates_with_scan_dir_blocking(&t.app).unwrap().imported;
        delete_with_folder(&t, &imported[0].id).unwrap();
        assert!(fs::symlink_metadata(&link).is_err(), "the link is still there");
        assert!(real.join("main.gd").is_file(), "the link's target was deleted");
    }

    #[test]
    fn deleting_a_template_keeps_the_users_folder_and_it_stays_deleted() {
        let (t, scan) = setup();
        let mine = folder(&scan, "Mine");
        let imported = sync_templates_with_scan_dir_blocking(&t.app).unwrap().imported;
        delete(&t, &imported[0].id);
        folder(&scan, "Other");
        sync_templates_with_scan_dir_blocking(&t.app).unwrap();
        let other = read_templates(&t.app).remove(0);
        assert_eq!(other.name, "Other");
        assert!(mine.join("main.gd").is_file(), "the user's folder was deleted");
        assert!(sync_templates_with_scan_dir_blocking(&t.app).unwrap().imported.is_empty(), "it came back");
        assert_eq!(read_templates(&t.app).len(), 1);
        // Removing the folder and adding it again is a deliberate re-add.
        fs::rename(&mine, t.root.join("aside")).unwrap();
        sync_templates_with_scan_dir_blocking(&t.app).unwrap();
        fs::rename(t.root.join("aside"), &mine).unwrap();
        assert_eq!(sync_templates_with_scan_dir_blocking(&t.app).unwrap().imported.len(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn a_deleted_template_from_a_linked_folder_stays_deleted() {
        let (t, scan) = setup();
        let real = folder(&t.root, "real");
        let link = scan.join("Linked");
        let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&real).output().unwrap();
        assert!(made.status.success());
        let imported = sync_templates_with_scan_dir_blocking(&t.app).unwrap().imported;
        delete(&t, &imported[0].id);
        let again = sync_templates_with_scan_dir_blocking(&t.app).unwrap().imported;
        fs::remove_dir(&link).unwrap();
        assert!(again.is_empty(), "it came back");
    }

    #[test]
    fn an_empty_scan_folder_does_not_forget_deletions() {
        let (t, scan) = setup();
        let mine = folder(&scan, "Mine");
        let imported = sync_templates_with_scan_dir_blocking(&t.app).unwrap().imported;
        delete(&t, &imported[0].id);
        fs::rename(&mine, t.root.join("aside")).unwrap();
        sync_templates_with_scan_dir_blocking(&t.app).unwrap();
        fs::rename(t.root.join("aside"), &mine).unwrap();
        assert!(sync_templates_with_scan_dir_blocking(&t.app).unwrap().imported.is_empty());
    }

    #[test]
    fn importing_does_not_write_into_the_users_folder() {
        let (t, scan) = setup();
        let mine = folder(&scan, "Mine");
        fs::write(mine.join("template.json"), "my own file").unwrap();
        assert_eq!(sync_templates_with_scan_dir_blocking(&t.app).unwrap().imported.len(), 1);
        assert_eq!(fs::read_to_string(mine.join("template.json")).unwrap(), "my own file");
    }

    #[test]
    fn sync_keeps_a_template_whose_source_was_never_in_this_scan_folder() {
        let (t, scan) = setup();
        folder(&scan, "Other");
        let dir = stored(&t, "restored", &t.root.join("elsewhere/Gone"));
        let result = sync_templates_with_scan_dir_blocking(&t.app).unwrap();
        assert!(result.removed.is_empty(), "{:?}", result.removed);
        assert!(dir.join("kept.gd").is_file());
    }

    #[test]
    fn sync_still_removes_a_template_whose_folder_was_removed_from_the_scan_folder() {
        let (t, scan) = setup();
        folder(&scan, "Other");
        let gone = folder(&scan, "Gone");
        sync_templates_with_scan_dir_blocking(&t.app).unwrap();
        fs::remove_dir_all(&gone).unwrap();
        assert_eq!(sync_templates_with_scan_dir_blocking(&t.app).unwrap().removed, vec!["Gone".to_string()]);
    }

    #[cfg(windows)]
    fn lock(path: &Path) -> fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn a_failed_copy_after_a_rename_keeps_the_template() {
        let (t, scan) = setup();
        let new_home = folder(&scan, "Renamed");
        let dir = stored(&t, "moved", &t.root.join("scan/old/Renamed"));
        let held = lock(&new_home.join("main.gd"));
        let result = sync_templates_with_scan_dir_blocking(&t.app).unwrap();
        drop(held);
        assert!(result.removed.is_empty(), "{:?}", result.removed);
        assert!(dir.join("template.json").is_file());
    }

    #[cfg(windows)]
    #[test]
    fn a_failed_replace_leaves_the_template_whole() {
        let (t, _scan) = setup();
        let dir = stored(&t, "tpl", &t.root.join("nowhere"));
        fs::write(dir.join("a.gd"), "a").unwrap();
        fs::write(dir.join("z.gd"), "z").unwrap();
        let src = download(&t);
        let held = lock(&dir.join("kept.gd"));
        let result = replace_template_files(&t.app, "tpl", &src, "2".into(), None, String::new());
        drop(held);
        assert!(result.is_err());
        assert!(dir.join("a.gd").is_file() && dir.join("z.gd").is_file() && dir.join("template.json").is_file());
        assert!(!dir.with_file_name(".tpl.updating").exists());
    }

    #[test]
    fn replacing_keeps_the_old_scan_copy_recoverable() {
        let (t, scan) = setup();
        let copy = folder(&scan, "Tpl");
        stored(&t, "tpl", &copy);
        let src = download(&t);
        replace_template_files(&t.app, "tpl", &src, "2".into(), None, String::new()).unwrap();
        assert!(copy.join("project.godot").is_file());
        #[cfg(windows)]
        assert!(t.binned().iter().any(|i| i.name.starts_with(".Tpl.previous")), "the old scan copy is in the Recycle Bin");
    }

    #[test]
    fn replacing_keeps_the_old_library_copy_recoverable() {
        let (t, _scan) = setup();
        stored(&t, "tpl", &t.root.join("nowhere"));
        let src = download(&t);
        replace_template_files(&t.app, "tpl", &src, "2".into(), None, String::new()).unwrap();
        #[cfg(windows)]
        assert!(t.binned().iter().any(|i| i.name.starts_with(".tpl.previous")), "the old copy is in the Recycle Bin");
    }

    #[test]
    fn legacy_folders_that_were_not_really_migrated_are_kept() {
        let t = TestApp::new();
        templates_root(&t.app);
        let legacy = t.root.join("data/templates");
        for name in ["first", "second"] {
            let d = folder(&legacy, name);
            write_template_json(&d, &template("same", None)).unwrap();
        }
        folder(&legacy, "no-record");
        consolidate_legacy_templates(&t.app);
        let kept = fs::read_to_string(template_dir(&t.app, "same").join("main.gd")).unwrap();
        let other = if kept == "first" { "second" } else { "first" };
        assert!(legacy.join(other).join("main.gd").is_file(), "a template with the same id was deleted");
        assert!(legacy.join("no-record/main.gd").is_file());
    }

    #[cfg(windows)]
    #[test]
    fn a_legacy_template_that_cannot_be_copied_is_not_deleted() {
        let t = TestApp::new();
        // The workspace exists already; creating the first one would itself move the legacy folder.
        templates_root(&t.app);
        let legacy = t.root.join("data/templates");
        for (name, id) in [("good", "good"), ("bad", "a?b")] {
            let d = folder(&legacy, name);
            write_template_json(&d, &template(id, None)).unwrap();
        }
        consolidate_legacy_templates(&t.app);
        assert!(legacy.join("bad/main.gd").is_file(), "the only copy was deleted");
        assert!(template_dir(&t.app, "good").join("main.gd").is_file());
        assert!(!legacy.join("good").exists(), "a migrated one must not be copied back later");
    }
}

#[cfg(test)]
mod replace_tests {
    use super::*;

    #[test]
    #[test]
    fn ids_with_separators_or_dots_are_not_safe() {
        for bad in ["", ".", "..", "a/b", "a\\b", "C:x", "..\\x"] {
            assert!(!is_safe_id(bad), "{bad}");
        }
        assert!(is_safe_id("3f2b9c4e-1111-2222-3333-444455556666"));
    }

    #[test]
    fn swap_in_replaces_files_and_keeps_metadata() {
        // Under a test folder, so the replaced copy is purged from the Recycle Bin afterwards.
        let t = crate::test_support::TestApp::new();
        let root = t.root.join("swap");
        let dir = root.join("tpl");
        let src = root.join("new");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("old.gd"), "old").unwrap();
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("project.godot"), "[application]").unwrap();
        fs::write(src.join("new.gd"), "new").unwrap();
        let template = ProjectTemplate {
            id: "t".into(),
            name: "T".into(),
            description: String::new(),
            godot_version: "4.3".into(),
            created_at: String::new(),
            source_project_id: None,
            source_path: None,
            path: dir.to_string_lossy().to_string(),
            keep_name: true,
            source_asset_id: Some("12".into()),
            source_asset_version: Some("2.0".into()),
            source_asset_revision: Some(7),
        };
        swap_in(&src, &dir, &template).unwrap();
        assert!(!dir.join("old.gd").exists());
        assert!(dir.join("new.gd").exists());
        let saved = read_template_json(&dir).unwrap();
        assert_eq!(saved.source_asset_revision, Some(7));
        assert!(!root.join(".tpl.updating").exists());
        fs::remove_dir_all(&root).unwrap();
    }
}
