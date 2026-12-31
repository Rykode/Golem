use crate::error::AppResult;
use crate::models::*;
use crate::persist;
use crate::projects;
use crate::AppHandle;
use uuid::Uuid;

pub(crate) fn read_categories_from(dir: &std::path::Path) -> Vec<Category> {
    persist::read_json_with_backup(&dir.join("categories.json"))
}

pub(crate) fn read_categories(app: &AppHandle) -> Vec<Category> {
    read_categories_from(&crate::workspace::active_workspace_dir(app))
}

/// For read-modify-write: a file that cannot be read is an error, never a reason to use the
/// backup and write it over the live file.
fn read_categories_strict(dir: &std::path::Path) -> Result<Vec<Category>, String> {
    persist::ensure_readable(&dir.join("categories.json")).map_err(|e| e.to_string())?;
    Ok(read_categories_from(dir))
}

pub(crate) fn write_categories_to(
    dir: &std::path::Path,
    categories: &Vec<Category>,
) -> AppResult<()> {
    let path = dir.join("categories.json");
    // If the old file was unreadable the caller started from an empty list; keep its bytes aside.
    persist::quarantine_if_unparseable(&path);
    persist::write_json_with_backup(&path, categories)
}

/// Serializes read-modify-write of the category list. The closure must not call into projects:
/// those take their own lock and the two orders would deadlock.
fn update_categories<R>(app: &AppHandle, change: impl FnOnce(&mut Vec<Category>) -> Result<R, String>) -> Result<R, String> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut cats = read_categories_strict(&crate::workspace::active_workspace_dir(app))?;
    let out = change(&mut cats)?;
    write_categories(app, &cats).map_err(|e| e.to_string())?;
    Ok(out)
}

pub(crate) fn write_categories(app: &AppHandle, categories: &Vec<Category>) -> AppResult<()> {
    write_categories_to(&crate::workspace::active_workspace_dir(app), categories)
}

fn normalize_folder(folder: &str) -> Option<String> {
    let trimmed = folder.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_trailing = trimmed.trim_end_matches(['/', '\\']);
    let value = if without_trailing.is_empty() {
        trimmed
    } else {
        without_trailing
    };
    Some(value.to_string())
}

fn folder_assignments(categories: &[Category]) -> Vec<(String, String)> {
    categories
        .iter()
        .flat_map(|c| {
            c.folders
                .iter()
                .map(|f| (c.name.clone(), f.clone()))
                .collect::<Vec<_>>()
        })
        .filter(|(_, folder)| !folder.trim().is_empty())
        .collect()
}

pub(crate) fn best_folder_match(
    assignments: &[(String, String)],
    project_path: &str,
) -> Option<String> {
    let mut best: Option<(usize, &str)> = None;
    for (name, folder) in assignments {
        if !projects::path_is_within(project_path, folder) {
            continue;
        }
        let specificity = folder.trim_end_matches(['/', '\\']).len();
        if best.is_none_or(|(best_len, _)| specificity > best_len) {
            best = Some((specificity, name.as_str()));
        }
    }
    best.map(|(_, name)| name.to_string())
}

pub(crate) fn category_for_path(app: &AppHandle, project_path: &str) -> Option<String> {
    let assignments = folder_assignments(&read_categories(app));
    best_folder_match(&assignments, project_path)
}

fn apply_folder_rules_within(app: &AppHandle, folder: &str) {
    let assignments = folder_assignments(&read_categories(app));
    let mut changed: Vec<(String, String, Option<String>)> = Vec::new();
    let updated = projects::update_projects(app, |projects| {
        for p in projects.iter_mut() {
            if !projects::path_is_within(&p.path, folder) {
                continue;
            }
            let next = best_folder_match(&assignments, &p.path);
            if p.category != next {
                p.category = next.clone();
                changed.push((p.path.clone(), p.id.clone(), next));
            }
        }
    });
    if updated.is_err() {
        return;
    }
    for (path, pid, category) in &changed {
        let _ = crate::project_identity::ensure_project_identity(path, pid, category.as_deref());
    }
}

pub fn list_categories(app: AppHandle) -> Vec<Category> {
    let mut cats = read_categories(&app);
    cats.sort_by_key(|c| c.sort_order);
    cats
}

pub(crate) fn ensure_category_exists(app: &AppHandle, name: &str) {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return;
    }
    if read_categories(app)
        .iter()
        .any(|c| c.name.eq_ignore_ascii_case(trimmed))
    {
        return;
    }
    let _ = create_category(app.clone(), trimmed.to_string(), None);
}

pub fn create_category(
    app: AppHandle,
    name: String,
    color: Option<String>,
) -> Result<Category, String> {
    let trimmed = name.trim().to_string();
    if trimmed.is_empty() {
        return Err("Category name can't be empty".into());
    }
    update_categories(&app, |cats| {
        if cats.iter().any(|c| c.name.eq_ignore_ascii_case(&trimmed)) {
            return Err("A category with this name already exists".into());
        }
        let next_order = cats
            .iter()
            .map(|c| c.sort_order)
            .max()
            .map(|m| m + 1)
            .unwrap_or(0);
        let effective_color = color.unwrap_or_else(default_accent);
        let category = Category {
            id: Uuid::new_v4().to_string(),
            name: trimmed,
            sort_order: next_order,
            color: effective_color,
            hidden: false,
            folders: vec![],
        };
        cats.push(category.clone());
        Ok(category)
    })
}

pub fn update_category(
    app: AppHandle,
    id: String,
    name: Option<String>,
    color: Option<String>,
    hidden: Option<bool>,
) -> Result<Category, String> {
    let (updated, renamed_from) = update_categories(&app, |cats| {
        let idx = cats
            .iter()
            .position(|c| c.id == id)
            .ok_or("Category not found")?;
        let mut renamed_from = None;

        if let Some(ref new_name) = name {
            let trimmed = new_name.trim().to_string();
            if trimmed.is_empty() {
                return Err("Category name can't be empty".into());
            }
            if cats
                .iter()
                .any(|c| c.id != id && c.name.eq_ignore_ascii_case(&trimmed))
            {
                return Err("A category with this name already exists".into());
            }
            if cats[idx].name != trimmed {
                renamed_from = Some(std::mem::replace(&mut cats[idx].name, trimmed));
            }
        }

        if let Some(ref new_color) = color {
            cats[idx].color = new_color.clone();
        }

        if let Some(hidden) = hidden {
            cats[idx].hidden = hidden;
        }

        Ok((cats[idx].clone(), renamed_from))
    })?;

    if let Some(old_name) = renamed_from {
        retag_projects(&app, &old_name, Some(&updated.name))?;
    }
    Ok(updated)
}

/// Moves every project in category `from` to `to`.
fn retag_projects(app: &AppHandle, from: &str, to: Option<&str>) -> Result<(), String> {
    let mut changed: Vec<(String, String)> = Vec::new();
    projects::update_projects(app, |all| {
        for p in all.iter_mut() {
            if p.category.as_deref() == Some(from) {
                p.category = to.map(str::to_string);
                changed.push((p.path.clone(), p.id.clone()));
            }
        }
    })?;
    for (path, pid) in &changed {
        crate::project_identity::ensure_project_identity(path, pid, to);
    }
    Ok(())
}

pub fn rename_category(app: AppHandle, id: String, name: String) -> Result<Category, String> {
    update_category(app, id, Some(name), None, None)
}

pub fn delete_category(app: AppHandle, id: String) -> Result<(), String> {
    let removed = update_categories(&app, |cats| {
        let idx = cats
            .iter()
            .position(|c| c.id == id)
            .ok_or("Category not found")?;
        Ok(cats.remove(idx))
    })?;

    retag_projects(&app, &removed.name, None)
}

pub fn reorder_categories(app: AppHandle, ordered_ids: Vec<String>) -> Result<(), String> {
    update_categories(&app, |cats| {
        for (i, id) in ordered_ids.iter().enumerate() {
            if let Some(c) = cats.iter_mut().find(|c| &c.id == id) {
                c.sort_order = i as i64;
            }
        }
        Ok(())
    })
}

pub fn add_category_folder(app: AppHandle, id: String, folder: String) -> Result<Category, String> {
    let Some(folder) = normalize_folder(&folder) else {
        return Err("Folder path can't be empty".into());
    };
    let (category, added) = update_categories(&app, |cats| {
        let idx = cats
            .iter()
            .position(|c| c.id == id)
            .ok_or("Category not found")?;

        if cats[idx]
            .folders
            .iter()
            .any(|f| projects::same_path(f, &folder))
        {
            return Ok((cats[idx].clone(), false));
        }

        if let Some(other) = cats
            .iter()
            .find(|c| c.id != id && c.folders.iter().any(|f| projects::same_path(f, &folder)))
        {
            return Err(format!(
                "This folder is already assigned to \"{}\"",
                other.name
            ));
        }

        cats[idx].folders.push(folder.clone());
        Ok((cats[idx].clone(), true))
    })?;
    if added {
        apply_folder_rules_within(&app, &folder);
    }
    Ok(category)
}

pub fn remove_category_folder(
    app: AppHandle,
    id: String,
    folder: String,
) -> Result<Category, String> {
    update_categories(&app, |cats| {
        let idx = cats
            .iter()
            .position(|c| c.id == id)
            .ok_or("Category not found")?;
        let before = cats[idx].folders.len();
        cats[idx]
            .folders
            .retain(|f| !projects::same_path(f, &folder));
        if cats[idx].folders.len() == before {
            return Err("This folder is not assigned to the category".into());
        }
        Ok(cats[idx].clone())
    })
}

#[cfg(test)]
mod lock_tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn an_unreadable_category_list_is_an_error() {
        let test = crate::test_support::TestApp::new();
        let dir = test.root.join("ws");
        std::fs::create_dir_all(dir.join("categories.json")).unwrap();
        assert!(read_categories_strict(&dir).is_err());
    }

    #[test]
    fn deleting_a_category_waits_for_another_project_update() {
        let test = crate::test_support::TestApp::new();
        test.project("p", &[]);
        let category = create_category(test.app.clone(), "Cat".into(), None).unwrap();
        projects::update_projects(&test.app, |list| list[0].category = Some("Cat".into())).unwrap();

        let (entered_tx, entered_rx) = mpsc::channel();
        let (go_tx, go_rx) = mpsc::channel::<()>();
        let app = test.app.clone();
        let holder = std::thread::spawn(move || {
            projects::update_projects(&app, |list| {
                entered_tx.send(()).unwrap();
                let _ = go_rx.recv_timeout(Duration::from_secs(5));
                list[0].name = "renamed".into();
            })
            .unwrap();
        });
        entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let app = test.app.clone();
        let deleter = std::thread::spawn(move || delete_category(app, category.id).unwrap());
        std::thread::sleep(Duration::from_millis(400));
        go_tx.send(()).unwrap();
        holder.join().unwrap();
        deleter.join().unwrap();

        let list = projects::read_projects(&test.app);
        assert_eq!(list[0].name, "renamed");
        assert_eq!(list[0].category, None, "the category change was overwritten");
    }
}
