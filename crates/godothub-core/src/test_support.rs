//! An app handle over a temporary folder, for tests that run the real backup and template code.

use crate::{AppHandle, EventSink, Host, Paths};
use std::path::PathBuf;
use std::sync::Arc;

struct NoEvents;
impl EventSink for NoEvents {
    fn emit(&self, _event: &str, _payload: &serde_json::value::RawValue) {}
}
struct NoHost;
impl Host for NoHost {
    fn show_main_window(&self) {}
    fn hide_main_window(&self) {}
    fn exit(&self, _code: i32) {}
    fn refresh_menus(&self) {}
}

pub(crate) struct TestApp {
    pub root: PathBuf,
    pub app: AppHandle,
    tag: String,
}

impl TestApp {
    pub fn new() -> Self {
        let tag = format!("godothub-t-{}", uuid::Uuid::new_v4());
        let root = std::env::temp_dir().join(&tag);
        std::fs::create_dir_all(&root).unwrap();
        let data = root.join("data");
        let app = AppHandle::new(Paths::at(data.clone(), data, root.join("cache")), Arc::new(NoEvents), Arc::new(NoHost));
        TestApp { root, app, tag }
    }

    /// Registers a project in this folder, with a `project.godot` and the given files.
    pub fn project(&self, id: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = self.root.join(id);
        for (name, content) in [("project.godot", "")].iter().chain(files) {
            let path = dir.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        let project: crate::models::Project = serde_json::from_value(serde_json::json!({
            "id": id, "name": id, "path": dir, "godot_version": "4.3",
            "created_at": "", "pinned": false, "sort_order": 0,
        }))
        .unwrap();
        crate::projects::write_projects_to(&crate::workspace::active_workspace_dir(&self.app), &vec![project]).unwrap();
        dir
    }

    /// Puts a zip of `files` where a download of `url` looks first, so nothing goes to the network.
    pub fn archive(&self, url: &str, files: &[(&str, &str)]) {
        use std::io::Write;
        let path = crate::asset_extras::archive_cache_file(&self.app, url).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, content) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    /// Recycle Bin entries that came from inside this test's folder.
    #[cfg(windows)]
    pub fn binned(&self) -> Vec<trash::TrashItem> {
        binned_under(&self.tag)
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        #[cfg(windows)]
        purge_binned(&self.tag);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Recycle Bin entries that came from a folder, or from inside one, whose name is `tag`. The tag
/// must be unique to one test run: everything it matches is the test's to delete.
#[cfg(windows)]
pub(crate) fn binned_under(tag: &str) -> Vec<trash::TrashItem> {
    trash::os_limited::list()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| i.original_parent.components().any(|c| c.as_os_str() == tag) || i.name == tag)
        .collect()
}

#[cfg(windows)]
pub(crate) fn purge_binned(tag: &str) {
    // One at a time: purging a folder's entry also removes the entries of what was in it.
    for item in binned_under(tag) {
        let _ = trash::os_limited::purge_all([item]);
    }
}
