use std::fs;
use std::path::{Path, PathBuf};

use crate::project_metadata::{is_metadata_entry, LEGACY_FILES, METADATA_DIR};

fn prepare_destination(src: &Path, dst: &Path) -> Result<(), String> {
    let source = src.canonicalize().map_err(|error| error.to_string())?;
    fs::create_dir_all(dst).map_err(|error| error.to_string())?;
    let destination = dst.canonicalize().map_err(|error| error.to_string())?;
    if source.starts_with(&destination) || destination.starts_with(&source) {
        return Err("Source and destination folders must not overlap".into());
    }
    Ok(())
}

// Only call on managed template folders or copy destinations, never the source project.
pub(crate) fn remove_identity_files(dir: &Path) -> Result<(), String> {
    let metadata = dir.join(METADATA_DIR);
    if metadata.exists() {
        remove_dir_force(&metadata)?;
    }
    for name in LEGACY_FILES {
        match fs::remove_file(dir.join(name)) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(())
}

pub(crate) fn copy_dir(src: &Path, dst: &Path, skip_dirs: &[&str]) -> Result<(), String> {
    prepare_destination(src, dst)?;
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy().to_string();
        if is_metadata_entry(&name) || skip_dirs.iter().any(|d| name_str == *d) {
            continue;
        }
        let src_path = entry.path();
        let dst_path = dst.join(&name);
        // Linked folders are skipped: following them can loop or pull in files from outside the project.
        let linked = entry.file_type().map(|t| t.is_symlink()).unwrap_or(false);
        if src_path.is_dir() {
            if !linked {
                copy_dir(&src_path, &dst_path, skip_dirs)?;
            }
        } else {
            fs::copy(&src_path, &dst_path).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// What asset installs did to existing folders: the files left alone, and enough to take it all back.
#[derive(Default)]
pub(crate) struct Merge {
    /// Files that were already there and differ from the download, relative to the folder merged into.
    pub kept: Vec<String>,
    created: Vec<PathBuf>,
    /// Overwritten files and where their old contents are.
    replaced: Vec<(PathBuf, PathBuf)>,
    saved: Option<PathBuf>,
}

impl Merge {
    /// Copies an asset into a folder. Asset installs merge into existing projects, so a file that is
    /// already there stays, unless it is inside one of the `owned` addon folders, which an earlier
    /// install of the same asset put there. The project's marker and settings are never taken from
    /// the download, nor is any identity it carries.
    pub fn add(&mut self, src: &Path, dst: &Path, owned: &[String]) -> Result<(), String> {
        prepare_destination(src, dst)?;
        let protect_project_file = dst.join("project.godot").is_file();
        self.walk(src, dst, "", owned, protect_project_file)
    }

    fn walk(&mut self, src: &Path, dst: &Path, inside: &str, owned: &[String], protect_project_file: bool) -> Result<(), String> {
        let mut entries = fs::read_dir(src)
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            let top = inside.is_empty();
            if is_metadata_entry(&name)
                || [".godot", ".git", "node_modules"].contains(&name_str.as_ref())
                || (top && protect_project_file && name_str == "project.godot")
            {
                continue;
            }
            let relative = if top { name_str.to_string() } else { format!("{inside}/{name_str}") };
            let (src_path, dst_path) = (entry.path(), dst.join(&name));
            let failed = |error: std::io::Error| format!("Could not install {relative}: {error}");
            if src_path.is_dir() {
                // Linked folders are skipped: following them can loop or pull in files from outside the download.
                if entry.file_type().is_ok_and(|t| t.is_symlink()) {
                    continue;
                }
                if !dst_path.is_dir() {
                    fs::create_dir(&dst_path).map_err(failed)?;
                    self.created.push(dst_path.clone());
                }
                self.walk(&src_path, &dst_path, &relative, owned, protect_project_file)?;
            } else if fs::symlink_metadata(&dst_path).is_err() {
                self.created.push(dst_path.clone());
                fs::copy(&src_path, &dst_path).map_err(failed)?;
            } else if same_contents(&src_path, &dst_path) {
                continue;
            } else if dst_path.is_file() && owned.iter().any(|folder| relative.starts_with(&format!("addons/{folder}/"))) {
                self.save(&dst_path)?;
                fs::copy(&src_path, &dst_path).map_err(failed)?;
            } else if !(top && is_project_owned_file(&name_str)) && !self.kept.contains(&relative) {
                self.kept.push(relative);
            }
        }
        Ok(())
    }

    fn save(&mut self, file: &Path) -> Result<(), String> {
        let folder = match &self.saved {
            Some(folder) => folder.clone(),
            None => {
                let folder = std::env::temp_dir().join(format!("godothub-merge-undo-{}", uuid::Uuid::new_v4()));
                fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
                self.saved = Some(folder.clone());
                folder
            }
        };
        let copy = folder.join(self.replaced.len().to_string());
        fs::copy(file, &copy).map_err(|error| format!("Could not back up {}: {error}", file.display()))?;
        self.replaced.push((file.to_path_buf(), copy));
        Ok(())
    }

    /// Takes back everything written. What could not be taken back is named in the error.
    pub fn undo(&mut self) -> Result<(), String> {
        let mut stuck = Vec::new();
        for (file, copy) in self.replaced.drain(..).rev() {
            if !same_contents(&copy, &file) && fs::copy(&copy, &file).is_err() {
                stuck.push(format!("{} (old copy at {})", file.display(), copy.display()));
            }
        }
        if !stuck.is_empty() {
            // The old copies are all that is left of those files.
            self.saved = None;
        }
        for path in self.created.drain(..).rev() {
            let removed = if path.is_dir() { fs::remove_dir(&path) } else { fs::remove_file(&path) };
            if removed.is_err_and(|error| error.kind() != std::io::ErrorKind::NotFound) {
                stuck.push(path.display().to_string());
            }
        }
        if stuck.is_empty() {
            Ok(())
        } else {
            Err(format!("These could not be restored: {}", stuck.join(", ")))
        }
    }
}

impl Drop for Merge {
    fn drop(&mut self) {
        if let Some(folder) = &self.saved {
            let _ = fs::remove_dir_all(folder);
        }
    }
}

fn same_contents(a: &Path, b: &Path) -> bool {
    use std::io::{BufReader, Read};
    let (Ok(a), Ok(b)) = (fs::File::open(a), fs::File::open(b)) else {
        return false;
    };
    let length = |file: &fs::File| file.metadata().map(|m| m.len()).ok();
    if length(&a) != length(&b) {
        return false;
    }
    let mut other = BufReader::new(b).bytes();
    BufReader::new(a).bytes().all(|byte| matches!((byte, other.next()), (Ok(x), Some(Ok(y))) if x == y))
}

// Repo files that come along in an asset zip but belong to the user's project, not to the asset.
fn is_project_owned_file(name: &str) -> bool {
    let lower = name.to_lowercase();
    const PREFIXES: &[&str] = &["readme", "license", "licence", "copying", "changelog", "contributing", "code_of_conduct", "security"];
    const NAMES: &[&str] = &[".gitignore", ".gitattributes", ".gitmodules", ".editorconfig", "icon.svg", "icon.png", "export_presets.cfg"];
    NAMES.contains(&lower.as_str()) || PREFIXES.iter().any(|p| lower.starts_with(p))
}

pub(crate) fn mirror_dir(src: &Path, dst: &Path, skip_dirs: &[&str]) -> Result<(), String> {
    prepare_destination(src, dst)?;

    fn prune(src: &Path, dst: &Path, skip_dirs: &[&str]) -> Result<(), String> {
        prepare_destination(src, dst)?;
        let mut src_entries: std::collections::HashMap<String, bool> =
            std::collections::HashMap::new();
        for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if is_metadata_entry(&entry.file_name()) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if skip_dirs.iter().any(|d| name == *d) {
                continue;
            }
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            src_entries.insert(name, is_dir);
        }

        for entry in fs::read_dir(dst).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name().to_string_lossy().to_string();
            if is_metadata_entry(&entry.file_name()) {
                remove_dir_force(&entry.path())?;
                continue;
            }
            if name == "template.json" || skip_dirs.iter().any(|d| name == *d) {
                continue;
            }
            let dst_is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            match src_entries.get(&name) {
                None => {
                    remove_dir_force(&entry.path())?;
                }
                Some(src_is_dir) if *src_is_dir != dst_is_dir => {
                    remove_dir_force(&entry.path())?;
                }
                Some(true) => {
                    prune(&src.join(&name), &entry.path(), skip_dirs)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    prune(src, dst, skip_dirs)?;
    copy_dir(src, dst, skip_dirs)
}

pub(crate) fn remove_dir_force(dir: &Path) -> Result<(), String> {
    #[allow(clippy::permissions_set_readonly_false)]
    fn clear_readonly(path: &Path) {
        if let Ok(meta) = fs::symlink_metadata(path) {
            if meta.file_type().is_symlink() {
                return;
            }
            let mut perms = meta.permissions();
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
    }

    fn walk(dir: &Path) -> Result<(), String> {
        let metadata = fs::symlink_metadata(dir).map_err(|error| error.to_string())?;
        if metadata.file_type().is_symlink() {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
                if metadata.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0 {
                    return fs::remove_dir(dir).map_err(|error| error.to_string());
                }
            }
            return fs::remove_file(dir).map_err(|error| error.to_string());
        }
        if dir.is_dir() {
            for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                let path = entry.path();
                clear_readonly(&path);
                if path.is_dir() {
                    walk(&path)?;
                } else {
                    fs::remove_file(&path).map_err(|e| e.to_string())?;
                }
            }
            fs::remove_dir(dir).map_err(|e| e.to_string())
        } else {
            clear_readonly(dir);
            fs::remove_file(dir).map_err(|e| e.to_string())
        }
    }

    walk(dir)
}

pub(crate) fn delete_dir_best_effort(dir: &Path) -> bool {
    trash::delete_all([dir])
        .map_err(|e| e.to_string())
        .or_else(|_| remove_dir_force(dir))
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("godothub-tfiles-{tag}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn asset_merge_keeps_existing_files_but_updates_owned_addons() {
        let root = scratch("merge");
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(src.join("addons/x")).unwrap();
        fs::create_dir_all(dst.join("addons/x")).unwrap();
        fs::write(src.join("README.md"), "asset").unwrap();
        fs::write(src.join("LICENSE"), "asset").unwrap();
        fs::write(src.join("addons/x/plugin.cfg"), "new").unwrap();
        fs::write(dst.join("README.md"), "mine").unwrap();
        fs::write(dst.join("addons/x/plugin.cfg"), "old").unwrap();
        Merge::default().add(&src, &dst, &["x".to_string()]).unwrap();
        assert_eq!(fs::read_to_string(dst.join("README.md")).unwrap(), "mine");
        assert_eq!(fs::read_to_string(dst.join("LICENSE")).unwrap(), "asset");
        assert_eq!(fs::read_to_string(dst.join("addons/x/plugin.cfg")).unwrap(), "new");
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(windows)]
    #[test]
    fn delete_dir_best_effort_sends_the_folder_to_the_recycle_bin() {
        let root = scratch("recycle");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("keep.txt"), "x").unwrap();
        let name = root.file_name().unwrap().to_string_lossy().into_owned();
        assert!(delete_dir_best_effort(&root));
        assert!(!root.exists());
        let binned: Vec<_> = trash::os_limited::list().unwrap().into_iter().filter(|i| i.name == name).collect();
        let found = binned.len();
        crate::test_support::purge_binned(&name);
        let left = crate::test_support::binned_under(&name).len();
        assert_eq!(left, 0, "the test left files in the Recycle Bin");
        assert_eq!(found, 1, "folder was deleted permanently");
    }
}
