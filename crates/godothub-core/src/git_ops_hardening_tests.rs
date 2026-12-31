//! Tests for the nested-project, pending-conflict, path-safety and tag-hiding fixes (included from `git_ops.rs`).

use super::*;
use std::fs;
use std::path::{Path, PathBuf};

fn sh(dir: &Path, args: &[&str]) {
    let base = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"];
    let all: Vec<&str> = base.iter().copied().chain(args.iter().copied()).collect();
    git_helpers::git_cmd(dir.to_str().unwrap(), all).unwrap();
}

fn repo(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("godothub-fix2-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    sh(&dir, &["init", "-q"]);
    dir
}

fn p(dir: &Path) -> &str {
    dir.to_str().unwrap()
}

fn commit(dir: &Path, file: &str, body: &str) {
    let full = dir.join(file);
    fs::create_dir_all(full.parent().unwrap()).unwrap();
    fs::write(full, body).unwrap();
    sh(dir, &["add", "."]);
    sh(dir, &["commit", "-q", "-m", file]);
}

fn branch(dir: &Path) -> String {
    git_helpers::git_cmd(p(dir), ["rev-parse", "--abbrev-ref", "HEAD"]).unwrap()
}

/// A repo whose project folder `game/` conflicts on `game/a.txt`; the merge has been started and failed.
fn conflicted_nested(name: &str) -> PathBuf {
    let dir = repo(name);
    commit(&dir, "game/a.txt", "base\n");
    let main = branch(&dir);
    sh(&dir, &["checkout", "-q", "-b", "side"]);
    commit(&dir, "game/a.txt", "side\n");
    sh(&dir, &["checkout", "-q", &main]);
    commit(&dir, "game/a.txt", "main\n");
    let identity = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"];
    let _ = git_helpers::git_raw(p(&dir), identity.iter().copied().chain(["merge", "side"]));
    dir
}

#[test]
fn unmerged_files_of_a_nested_project_are_relative_to_the_project_folder() {
    let dir = conflicted_nested("nested");
    let project = dir.join("game");
    let found = unmerged_files(p(&project), &[]).unwrap();
    let anywhere = unmerged_anywhere(p(&project), &[]).unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(found, vec!["a.txt".to_string()]);
    assert_eq!(anywhere, vec!["game/a.txt".to_string()]);
}

#[test]
fn unmerged_files_reports_a_git_failure_as_an_error() {
    let dir = std::env::temp_dir().join(format!("godothub-fix2-missing-{}", std::process::id()));
    assert!(unmerged_files(p(&dir), &[]).is_err());
}

#[test]
fn a_merge_is_refused_while_conflicts_are_pending_even_without_merge_head() {
    let dir = conflicted_nested("pending");
    // What a stash pop conflict leaves: unmerged paths and no MERGE_HEAD.
    let merge_head = dir.join(".git").join("MERGE_HEAD");
    fs::remove_file(&merge_head).unwrap();
    let before = fs::read_to_string(dir.join("game/a.txt")).unwrap();
    let result = merge_branch(p(&dir), "side", MergeStrategy::Squash, &[]);
    let after = fs::read_to_string(dir.join("game/a.txt")).unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert!(result.unwrap_err().contains("pending conflicts"));
    assert_eq!(before, after, "the half resolved file is not touched");
}

#[test]
fn restoring_never_writes_through_a_symlinked_folder() {
    #[cfg(unix)]
    {
        let dir = repo("symlink");
        let outside = std::env::temp_dir().join(format!("godothub-fix2-outside-{}", std::process::id()));
        fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("link")).unwrap();
        let result = write_restored_file(p(&dir), "link/x.txt", "100644", b"data");
        let leaked = outside.join("x.txt").exists();
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&outside);
        assert!(result.is_err());
        assert!(!leaked);
    }
}

#[test]
fn snapshot_paths_with_stream_or_short_name_forms_are_refused_on_windows_only() {
    assert!(!safe_relative_path(".git"));
    assert!(!safe_relative_path("a/../b"));
    assert!(safe_relative_path("src/a.gd"));
    let colon = safe_relative_path("notes: draft.txt");
    let stream = safe_relative_path(".git::$INDEX_ALLOCATION/config");
    let short = safe_relative_path("PROGRA~1/x");
    if cfg!(windows) {
        assert!(!colon && !stream && !short);
    } else {
        assert!(colon, "a colon is a normal character on Linux");
    }
}

#[test]
fn an_escaped_leading_space_stays_and_the_duplicate_check_skips_a_bom() {
    assert_eq!(normalize_ignore_pattern("\\ lead").unwrap(), "\\ lead");
    assert!(normalize_ignore_pattern("   ").is_err());
    let dir = repo("ignorebom");
    fs::write(dir.join(".gitignore"), "\u{feff}build/\n").unwrap();
    let result = ignore_add(p(&dir), "build/", IgnoreScope::Repo, &[]).unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert!(!result.added);
}

#[test]
fn the_internal_upgrade_tags_are_not_listed_or_pushed() {
    let dir = repo("hidetags");
    commit(&dir, "a.txt", "a");
    sh(&dir, &["tag", "v1"]);
    sh(&dir, &["tag", "godothub/pre-4.4-20261202-1530"]);
    let tags = list_tags(p(&dir), &[]).unwrap();
    let push = push_tag(p(&dir), "origin", "godothub/pre-4.4-20261202-1530", &[]);
    let _ = fs::remove_dir_all(&dir);
    let names: Vec<&str> = tags.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, vec!["v1"]);
    assert!(push.is_err());
}

#[test]
fn removing_a_file_never_removes_the_project_folder_it_was_in() {
    let dir = repo("projroot");
    let project = dir.join("game");
    fs::create_dir_all(project.join("sub")).unwrap();
    fs::write(project.join("sub/x.txt"), "x").unwrap();
    let done = remove_below(p(&dir), p(&project), "game/sub/x.txt").unwrap();
    let project_exists = project.exists();
    let sub_exists = project.join("sub").exists();
    let _ = fs::remove_dir_all(&dir);
    assert!(done);
    assert!(project_exists, "the project folder stays");
    assert!(!sub_exists, "the folder it emptied goes");
}

#[test]
fn a_snapshot_includes_conflicted_files_and_leaves_out_the_godot_cache() {
    let dir = conflicted_nested("snapconflict");
    fs::create_dir_all(dir.join("game/.godot")).unwrap();
    fs::write(dir.join("game/.godot/cache.bin"), "x").unwrap();
    let (id, left_out) = snapshot_before_noted(p(&dir), "test", &[]).unwrap();
    let id = id.expect("the conflicted file is saved");
    let files = snapshot_files(&repo_ctx(p(&dir), &[]).unwrap(), &id, &[]).unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert!(files.contains(&"game/a.txt".to_string()), "{files:?}");
    assert_eq!(left_out, vec!["game/.godot/cache.bin".to_string()]);
}

/// A file link, or `false` where this machine may not create links (the test then has nothing to show).
fn link_file(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(target, link).is_ok();
    #[cfg(windows)]
    return std::os::windows::fs::symlink_file(target, link).is_ok();
}

/// A folder link: a junction on Windows, which needs no privilege.
fn link_dir(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    assert!(std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .unwrap()
        .status
        .success());
}

#[test]
fn restoring_a_link_never_writes_through_the_link_that_is_there() {
    let dir = repo("linkover");
    let outside = repo("linkover-outside");
    fs::write(outside.join("victim.txt"), "keep me").unwrap();
    if link_file(&outside.join("victim.txt"), &dir.join("l")) {
        write_restored_file(p(&dir), "l", "120000", b"other.txt").unwrap();
        let victim = fs::read_to_string(outside.join("victim.txt")).unwrap();
        assert_eq!(victim, "keep me");
    }
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&outside);
}

#[test]
fn a_discarded_link_is_restored_as_a_link() {
    let dir = repo("linkback");
    sh(&dir, &["config", "core.symlinks", "true"]);
    sh(&dir, &["config", "core.autocrlf", "false"]);
    fs::create_dir_all(dir.join("sub")).unwrap();
    fs::write(dir.join("sub/one.txt"), "one").unwrap();
    fs::write(dir.join("sub/two.txt"), "two").unwrap();
    let native = |s: &str| PathBuf::from_iter(s.split('/'));
    if link_file(&native("sub/one.txt"), &dir.join("l")) {
        sh(&dir, &["add", "."]);
        sh(&dir, &["commit", "-q", "-m", "link"]);
        fs::remove_file(dir.join("l")).unwrap();
        assert!(link_file(&native("sub/two.txt"), &dir.join("l")));
        let result = discard_safe(p(&dir), &["l".to_string()], &[]).unwrap();
        restore_snapshot(p(&dir), &result.snapshot_id, &[]).unwrap();
        let is_link = fs::symlink_metadata(dir.join("l")).unwrap().is_symlink();
        let through = fs::read_to_string(dir.join("l")).unwrap();
        let one = fs::read_to_string(dir.join("sub/one.txt")).unwrap();
        let status = git_helpers::git_cmd(p(&dir), ["status", "--short"]).unwrap();
        assert!(is_link, "restored as a plain file: {status}");
        assert_eq!(through, "two");
        assert_eq!(one, "one", "the old link's target is not written");
        assert_eq!(status.trim(), "M l", "a changed link, not a type change");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn removing_never_deletes_through_a_linked_folder() {
    let dir = repo("rmlink");
    let outside = repo("rmlink-outside");
    fs::write(outside.join("x.png"), "outside").unwrap();
    link_dir(&outside, &dir.join("docs"));
    let done = remove_below(p(&dir), p(&dir), "docs/x.png");
    let survived = outside.join("x.png").exists();
    let link_stays = fs::symlink_metadata(dir.join("docs")).is_ok();
    let _ = fs::remove_dir(dir.join("docs"));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&outside);
    assert!(survived, "the file outside the repository is not deleted");
    assert!(link_stays);
    assert_eq!(done, Ok(false), "reported as left alone");
}

#[test]
fn restoring_over_a_conflicted_file_saves_it_first() {
    let dir = conflicted_nested("restoreconflict");
    fs::remove_file(dir.join(".git/MERGE_HEAD")).unwrap();
    sh(&dir, &["config", "core.autocrlf", "false"]);
    let older = snapshot_before_noted(p(&dir), "older", &[]).unwrap().0.unwrap();
    fs::write(dir.join("game/a.txt"), "hand edit\n").unwrap();
    restore_snapshot(p(&dir), &older, &[]).unwrap();
    let saved: Vec<String> = list_snapshots(p(&dir), &[])
        .unwrap()
        .into_iter()
        .filter(|s| s.label == "Before restoring a snapshot")
        .map(|s| s.id)
        .collect();
    assert_eq!(saved.len(), 1, "the conflicted file is saved before it is overwritten");
    restore_snapshot(p(&dir), &saved[0], &[]).unwrap();
    let back = fs::read_to_string(dir.join("game/a.txt")).unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(back, "hand edit\n");
}

/// `game/` is the project folder; only `top.txt`, outside it, differs between `main` (checked out) and `side`.
fn root_conflict(name: &str) -> PathBuf {
    let dir = repo(name);
    sh(&dir, &["config", "core.autocrlf", "false"]);
    sh(&dir, &["config", "user.name", "t"]);
    sh(&dir, &["config", "user.email", "t@t"]);
    sh(&dir, &["config", "commit.gpgsign", "false"]);
    sh(&dir, &["checkout", "-q", "-b", "main"]);
    commit(&dir, "game/a.txt", "a\n");
    commit(&dir, "top.txt", "base\n");
    sh(&dir, &["checkout", "-q", "-b", "side"]);
    commit(&dir, "top.txt", "side\n");
    sh(&dir, &["checkout", "-q", "main"]);
    commit(&dir, "top.txt", "main\n");
    dir
}

#[test]
fn a_squash_that_conflicts_outside_the_project_folder_is_rolled_back() {
    let dir = root_conflict("rootsquash");
    let result = merge_branch(p(&dir.join("game")), "side", MergeStrategy::Squash, &[]);
    let status = git_helpers::git_cmd(p(&dir), ["status", "--porcelain"]).unwrap();
    let _ = fs::remove_dir_all(&dir);
    let result = result.unwrap();
    assert_eq!(result.state, MergeState::Conflicts);
    assert_eq!(result.conflicts, vec!["../top.txt".to_string()]);
    assert_eq!(status, "");
}

#[test]
fn a_cherry_pick_that_conflicts_outside_the_project_folder_reports_it() {
    let dir = root_conflict("rootpick");
    let project = dir.join("game");
    let side = git_helpers::git_cmd(p(&dir), ["rev-parse", "side"]).unwrap();
    let result = start_sequence(p(&project), Sequence::CherryPick, &[side], &[]);
    let listed = unmerged_files(p(&project), &[]).unwrap();
    // The listed path is what the resolve buttons hand back to git from the project folder.
    let resolved = git_helpers::git_cmd(p(&project), ["checkout", "--theirs", "--", "../top.txt"])
        .and_then(|_| git_helpers::git_cmd(p(&project), ["add", "--", "../top.txt"]));
    let left = unmerged_files(p(&project), &[]).unwrap();
    let _ = fs::remove_dir_all(&dir);
    let result = result.unwrap();
    assert_eq!(result.state, MergeState::Conflicts);
    assert_eq!(result.conflicts, vec!["../top.txt".to_string()]);
    assert_eq!(listed, vec!["../top.txt".to_string()]);
    assert!(resolved.is_ok());
    assert!(left.is_empty());
}

#[test]
fn restoring_a_conflicted_file_does_not_stage_its_deletion() {
    let dir = conflicted_nested("conflictindex");
    fs::remove_file(dir.join(".git/MERGE_HEAD")).unwrap();
    sh(&dir, &["config", "core.autocrlf", "false"]);
    let id = snapshot_before_noted(p(&dir), "x", &[]).unwrap().0.unwrap();
    sh(&dir, &["reset", "-q", "--hard"]);
    restore_snapshot(p(&dir), &id, &[]).unwrap();
    let status = git_helpers::git_cmd(p(&dir), ["status", "--porcelain"]).unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(status, " M game/a.txt");
}
