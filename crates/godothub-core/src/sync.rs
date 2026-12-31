use crate::persist;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use crate::AppHandle;

const GIST_DESCRIPTION: &str = "GodotHub workspace backup";
const BACKUP_FILE_NAME: &str = "godothub-workspace-backup.json";

#[derive(Clone, Serialize, Deserialize)]
struct SyncState {
    gist_id: String,
    gist_url: String,
    pushed_at: String,
    /// Whether this computer pushed this backup or found it in the signed-in account. Missing in
    /// files written before it was recorded.
    #[serde(default)]
    trusted: Option<bool>,
    /// GitHub's `updated_at` of the content this computer last pushed or pulled; empty when it has
    /// done neither. Missing in files written before it was recorded.
    #[serde(default)]
    synced_at: Option<String>,
}

/// A link the user pasted is only held here until the restore is confirmed, so cancelling leaves the
/// saved one, which is what a push writes to, as it was.
static PENDING_LINK: Mutex<Option<SyncState>> = Mutex::new(None);

/// How far behind GitHub's clock a time taken from this computer's clock may be.
const CLOCK_SLACK_MINUTES: i64 = 5;

fn pending_link() -> Option<SyncState> {
    PENDING_LINK.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// An empty input forgets the pasted link.
fn save_link(file: &Path, pending: &mut Option<SyncState>, input: &str) -> Result<(), String> {
    if input.trim().is_empty() {
        *pending = None;
        return Ok(());
    }
    let gist_id = gist_id_from_input(input)?;
    let saved: Option<SyncState> = persist::read_json_opt(file);
    *pending = Some(saved.filter(|s| s.gist_id == gist_id).unwrap_or_else(|| SyncState {
        gist_url: match input.trim() {
            url if url.contains("://") => url.to_string(),
            _ => format!("https://gist.github.com/{gist_id}"),
        },
        gist_id,
        pushed_at: String::new(),
        trusted: Some(false),
        synced_at: Some(String::new()),
    }));
    Ok(())
}

fn restore_target(file: &Path, pending: &Option<SyncState>) -> Option<SyncState> {
    pending.clone().or_else(|| persist::read_json_opt(file))
}

/// A backup is applied as trusted when it is this computer's own, or owned by the signed-in account.
fn is_trusted(state: &SyncState, owner: Option<&str>, me: Option<&str>) -> bool {
    // Before this was recorded, only a pasted link was saved without a time.
    state.trusted.unwrap_or(!state.pushed_at.is_empty())
        || owner.zip(me).is_some_and(|(owner, me)| owner.eq_ignore_ascii_case(me))
}

/// Refuses a push over content this computer has not seen.
fn check_push(state: &SyncState, remote_updated_at: Option<&str>) -> Result<(), String> {
    let parse = |t: &str| chrono::DateTime::parse_from_rfc3339(t).ok();
    let baseline = match &state.synced_at {
        Some(synced) => parse(synced),
        // A GitHub time (ending in Z) was saved for a backup that had only been found, not pulled.
        None if state.pushed_at.ends_with('Z') => None,
        None => parse(&state.pushed_at).map(|t| t + chrono::Duration::minutes(CLOCK_SLACK_MINUTES)),
    };
    if baseline.zip(remote_updated_at.and_then(parse)).is_some_and(|(seen, remote)| remote <= seen) {
        return Ok(());
    }
    let when = remote_updated_at.unwrap_or("at an unknown time");
    Err(format!(
        "The cloud backup was last updated {when}, and this computer has not pulled that version. \
         Pull it first so it is not overwritten, then push again."
    ))
}

/// Saves the link a restore came from, with what this computer has now seen of it.
fn record_pull(file: &Path, state: SyncState, remote_updated_at: Option<&str>, trusted: bool) {
    let pushed_at = match state.pushed_at.as_str() {
        "" => remote_updated_at.unwrap_or_default().to_string(),
        kept => kept.to_string(),
    };
    let synced_at = Some(remote_updated_at.unwrap_or_default().to_string());
    let _ = persist::write_json(file, &SyncState { pushed_at, synced_at, trusted: Some(trusted), ..state });
}

fn persistent_gist_dir(app: &AppHandle) -> Result<PathBuf, String> {
    if let Ok(home) = app.path().home_dir() {
        Ok(home.join(".godothub"))
    } else {
        app.path().app_data_dir().map_err(|_| "No app data folder is available".to_string())
    }
}

fn sync_state_file(app: &AppHandle) -> Result<PathBuf, String> {
    let base = persistent_gist_dir(app)?;
    if !base.exists() {
        let _ = fs::create_dir_all(&base);
    }
    Ok(base.join("gist-sync.json"))
}

fn read_sync_state(app: &AppHandle) -> Option<SyncState> {
    persist::read_json_opt(&sync_state_file(app).ok()?)
}

fn write_sync_state(app: &AppHandle, state: &SyncState) {
    if let Ok(path) = sync_state_file(app) {
        let _ = persist::write_json(&path, state);
    }
}

pub async fn gist_sync_get_info(app: AppHandle) -> Option<GistSyncResult> {
    if let Some(state) = read_sync_state(&app) {
        return Some(state.into());
    }
    let token = github_token(&app)?;
    let client = client().ok()?;
    let found = find_backup_gist(&client, &token).await.ok()??;
    let state = SyncState {
        gist_id: found.id,
        gist_url: found.html_url,
        pushed_at: found.updated_at.unwrap_or_default(), trusted: Some(true), synced_at: Some(String::new()),
    };
    write_sync_state(&app, &state);
    Some(state.into())
}

fn github_token(app: &AppHandle) -> Option<String> {
    crate::git_auth::github_oauth_token(app).or_else(|| {
        crate::settings::read_settings(app)
            .github_token
            .filter(|t| !t.trim().is_empty())
    })
}

fn client() -> Result<reqwest::Client, String> {
    crate::http::client()
}

fn gist_error_message(status: reqwest::StatusCode, context: &str) -> String {
    match status.as_u16() {
        401 => format!(
            "{context}: GitHub token is invalid or expired. \
             Go to Settings → Git and re-sign in with GitHub."
        ),
        403 => format!(
            "{context}: Forbidden (HTTP 403). Your token may be rate-limited or \
             missing the required \"gist\" scope. Go to Settings → Git, \
             disconnect GitHub, and re-sign in."
        ),
        404 => format!(
            "{context}: Gist not found (HTTP 404). It may have been deleted on GitHub, \
             or your token lacks the \"gist\" scope. Re-authorize in Settings → \
             Git, then push a new backup."
        ),
        422 => format!(
            "{context}: GitHub rejected the request (HTTP 422). \
             The workspace data may be too large for a single gist."
        ),
        500..=599 => format!(
            "{context}: GitHub server error (HTTP {}). Try again later.",
            status
        ),
        _ => format!("{context}: GitHub API returned HTTP {status}"),
    }
}

#[derive(Serialize)]
pub struct GistSyncResult {
    pub gist_url: String,
    pub gist_id: String,
    pub pushed_at: String,
}

impl From<SyncState> for GistSyncResult {
    fn from(s: SyncState) -> Self {
        GistSyncResult {
            gist_url: s.gist_url,
            gist_id: s.gist_id,
            pushed_at: s.pushed_at,
        }
    }
}

#[derive(Deserialize)]
struct GistResponse {
    id: String,
    html_url: String,
    #[serde(default)]
    updated_at: Option<String>,
}

#[derive(Deserialize)]
struct GistOwner {
    login: String,
}

#[derive(Deserialize)]
struct GistDetail {
    files: HashMap<String, GistFile>,
    #[serde(default)]
    updated_at: Option<String>,
    #[serde(default)]
    owner: Option<GistOwner>,
}

#[derive(Deserialize)]
struct GistFile {
    content: String,
    #[serde(default)]
    truncated: bool,
    #[serde(default)]
    raw_url: Option<String>,
}

async fn full_gist_content(
    client: &reqwest::Client,
    token: &str,
    file: &GistFile,
) -> Result<String, String> {
    if !file.truncated {
        return Ok(file.content.clone());
    }
    let raw_url = file
        .raw_url
        .as_ref()
        .ok_or("Gist file is truncated but GitHub did not provide a raw_url")?;
    let resp = client
        .get(raw_url)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!(
            "Failed to fetch full backup content (HTTP {status}). The gist file was too large to load in one request; try again or check your connection."
        ));
    }
    resp.text().await.map_err(|e| e.to_string())
}

const GISTS_PER_PAGE: usize = 100;
const MAX_GIST_PAGES: usize = 5;
const NO_BACKUP_MESSAGE: &str = "No cloud backup found for this GitHub account. \
     Push one first, or paste the URL of an existing backup gist below.";

#[derive(Deserialize)]
struct GistSummary {
    id: String,
    html_url: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    updated_at: Option<String>,
    #[serde(default)]
    files: HashMap<String, serde_json::Value>,
}

struct BackupGist {
    id: String,
    html_url: String,
    updated_at: Option<String>,
}

/// A gist belongs to GodotHub when it carries the workspace backup file, or at
/// least the backup description in case the file was renamed on GitHub.
fn is_backup_gist(description: Option<&str>, files: &HashMap<String, serde_json::Value>) -> bool {
    files.contains_key(BACKUP_FILE_NAME) || description == Some(GIST_DESCRIPTION)
}

/// Pick the newest backup gist out of a listing, preferring gists that still
/// carry the backup file over ones matched by description alone. GitHub does
/// not document the order of `/gists`, so we rank the matches ourselves.
fn pick_backup_gist(gists: Vec<GistSummary>) -> Option<BackupGist> {
    let mut best: Option<(bool, BackupGist)> = None;
    for gist in gists {
        if !is_backup_gist(gist.description.as_deref(), &gist.files) {
            continue;
        }
        let candidate = (
            gist.files.contains_key(BACKUP_FILE_NAME),
            BackupGist {
                id: gist.id,
                html_url: gist.html_url,
                updated_at: gist.updated_at,
            },
        );
        let key = |c: &(bool, BackupGist)| (c.0, c.1.updated_at.clone().unwrap_or_default());
        if best
            .as_ref()
            .is_none_or(|current| key(&candidate) > key(current))
        {
            best = Some(candidate);
        }
    }
    best.map(|(_, gist)| gist)
}

async fn find_backup_gist(
    client: &reqwest::Client,
    token: &str,
) -> Result<Option<BackupGist>, String> {
    let mut gists: Vec<GistSummary> = Vec::new();
    for page in 1..=MAX_GIST_PAGES {
        let resp = client
            .get(format!(
                "https://api.github.com/gists?per_page={GISTS_PER_PAGE}&page={page}"
            ))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let status = resp.status();
        if !status.is_success() {
            return Err(gist_error_message(status, "Failed to list your gists"));
        }
        let page_gists: Vec<GistSummary> = resp.json().await.map_err(|e| e.to_string())?;
        let fetched = page_gists.len();
        gists.extend(page_gists);
        if fetched < GISTS_PER_PAGE {
            break;
        }
    }
    Ok(pick_backup_gist(gists))
}

async fn resolve_sync_state(
    app: &AppHandle,
    client: &reqwest::Client,
    token: &str,
) -> Result<SyncState, String> {
    if let Some(state) = read_sync_state(app) {
        return Ok(state);
    }
    match find_backup_gist(client, token).await? {
        Some(found) => {
            let state = SyncState {
                gist_id: found.id,
                gist_url: found.html_url,
                pushed_at: found.updated_at.unwrap_or_default(), trusted: Some(true), synced_at: Some(String::new()),
            };
            write_sync_state(app, &state);
            Ok(state)
        }
        None => Err(NO_BACKUP_MESSAGE.into()),
    }
}

async fn create_gist(
    client: &reqwest::Client,
    token: &str,
    content: &str,
) -> Result<GistResponse, String> {
    let body = serde_json::json!({
        "description": GIST_DESCRIPTION,
        "public": false,
        "files": { BACKUP_FILE_NAME: { "content": content } }
    });
    let resp = client
        .post("https://api.github.com/gists")
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = resp.status();
    if !status.is_success() {
        return Err(gist_error_message(status, "Failed to create gist"));
    }
    resp.json().await.map_err(|e| e.to_string())
}

async fn update_gist(
    client: &reqwest::Client,
    token: &str,
    id: &str,
    content: &str,
) -> Result<GistResponse, String> {
    let body = serde_json::json!({
        "description": GIST_DESCRIPTION,
        "files": { BACKUP_FILE_NAME: { "content": content } }
    });
    let resp = client
        .patch(format!("https://api.github.com/gists/{id}"))
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = resp.status();
    if !status.is_success() {
        return Err(gist_error_message(status, "Failed to update gist"));
    }
    resp.json().await.map_err(|e| e.to_string())
}

async fn get_gist(client: &reqwest::Client, token: &str, id: &str, context: &str) -> Result<GistDetail, String> {
    let resp = client
        .get(format!("https://api.github.com/gists/{id}"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = resp.status();
    if !status.is_success() {
        return Err(gist_error_message(status, context));
    }
    resp.json().await.map_err(|e| e.to_string())
}

/// The signed-in account's name, or None when it cannot be asked (the backup is then not trusted
/// on that account alone).
async fn signed_in_login(client: &reqwest::Client, token: &str) -> Option<String> {
    let resp = client.get("https://api.github.com/user").bearer_auth(token).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<GistOwner>().await.ok().map(|user| user.login)
}

pub async fn gist_sync_push(app: AppHandle) -> Result<GistSyncResult, String> {
    let token = github_token(&app).ok_or(
        "No GitHub token found. Add one in Settings → Git or sign in with Git auth.",
    )?;
    let backup = crate::backup::build_app_backup(&app)?;
    let content = serde_json::to_string_pretty(&backup).map_err(|e| e.to_string())?;
    let client = client()?;

    let gist = match read_sync_state(&app) {
        Some(state) => {
            let updated = match get_gist(&client, &token, &state.gist_id, "Failed to check the cloud backup").await {
                Ok(remote) => {
                    check_push(&state, remote.updated_at.as_deref())?;
                    update_gist(&client, &token, &state.gist_id, &content).await
                }
                Err(e) => Err(e),
            };
            match updated {
                Ok(gist) => gist,
                // A new gist only when the old one is gone (HTTP 404). A rate limit, a server error or a
                // timeout must not orphan the existing backup and start a second one.
                Err(update_err) if update_err.contains("HTTP 404") => {
                    eprintln!("Gist update failed ({update_err}), creating a new one...");
                    create_gist(&client, &token, &content).await?
                }
                Err(update_err) => return Err(update_err),
            }
        }
        None => match find_backup_gist(&client, &token).await {
            // This machine has never synced, so it may not hold what the backup holds. Pulling first
            // records the link; pushing blind would replace another PC's data.
            Ok(Some(found)) => {
                let when = found.updated_at.as_deref().filter(|t| !t.is_empty()).unwrap_or("an unknown time");
                return Err(format!(
                    "A cloud backup already exists for this GitHub account (last updated {when}). \
                     Pull it first so it is not overwritten, then push again."
                ));
            }
            Ok(None) => create_gist(&client, &token, &content).await?,
            // Creating one here would orphan a backup that merely could not be listed right now.
            Err(err) => return Err(err),
        },
    };
    let (id, url) = (gist.id, gist.html_url);
    let pushed_at = chrono::Utc::now().to_rfc3339();
    write_sync_state(
        &app,
        &SyncState {
            gist_id: id.clone(),
            gist_url: url.clone(),
            pushed_at: pushed_at.clone(),
            trusted: Some(true),
            synced_at: Some(gist.updated_at.unwrap_or_else(|| pushed_at.clone())),
        },
    );
    Ok(GistSyncResult {
        gist_url: url,
        gist_id: id,
        pushed_at,
    })
}

pub fn gist_sync_save_gist_url(app: AppHandle, gist_url: String) -> Result<(), String> {
    let file = sync_state_file(&app)?;
    save_link(&file, &mut PENDING_LINK.lock().unwrap_or_else(|e| e.into_inner()), &gist_url)
}

/// What a restore reads: the pasted link if one is waiting, else the saved or discovered backup.
async fn restore_state(app: &AppHandle, client: &reqwest::Client, token: &str) -> Result<SyncState, String> {
    match restore_target(&sync_state_file(app)?, &pending_link()) {
        Some(state) => Ok(state),
        None => resolve_sync_state(app, client, token).await,
    }
}

#[derive(Serialize)]
pub struct RestorePreview {
    pub workspace_count: usize,
    pub workspace_names: Vec<String>,
    pub project_count: usize,
    pub category_count: usize,
    pub template_count: usize,
    pub has_time_stats: bool,
    pub todo_count: usize,
    pub version_scan_dirs: Vec<String>,
    pub project_scan_dirs: Vec<String>,
}

pub async fn gist_sync_fetch_backup(app: AppHandle) -> Result<RestorePreview, String> {
    let token = github_token(&app).ok_or(
        "No GitHub token found. Add one in Settings → Git or sign in with Git auth.",
    )?;
    let client = client()?;
    let state = restore_state(&app, &client, &token).await?;
    let detail = get_gist(&client, &token, &state.gist_id, "Failed to fetch gist").await?;
    let file = detail
        .files
        .get(BACKUP_FILE_NAME)
        .ok_or("Backup file not found in the synced gist")?;
    let content = full_gist_content(&client, &token, file).await?;
    let backup: crate::backup::AppBackup =
        serde_json::from_str(&content).map_err(|e| e.to_string())?;
    let mut project_count = 0;
    let mut category_count = 0;
    let mut template_count = 0;
    let mut has_time_stats = false;
    let mut todo_count = 0;
    let mut workspace_names = Vec::new();
    let mut version_scan_dirs = Vec::new();
    let mut project_scan_dirs = Vec::new();
    for wb in &backup.workspaces {
        workspace_names.push(wb.workspace_name());
        project_count += wb.project_count();
        category_count += wb.category_count();
        template_count += wb.template_count();
        todo_count += wb.todo_count();
        if wb.has_time_stats() {
            has_time_stats = true;
        }
        if version_scan_dirs.is_empty() {
            version_scan_dirs = wb.version_scan_dirs().clone();
        }
        if project_scan_dirs.is_empty() {
            project_scan_dirs = wb.project_scan_dirs().clone();
        }
    }
    Ok(RestorePreview {
        workspace_count: backup.workspaces.len(),
        workspace_names,
        project_count,
        category_count,
        template_count,
        has_time_stats,
        todo_count,
        version_scan_dirs,
        project_scan_dirs,
    })
}

/// Fetches the backup behind `state`, applies it and remembers the link.
async fn restore_from(
    app: &AppHandle,
    client: &reqwest::Client,
    token: &str,
    state: SyncState,
) -> Result<(crate::models::AppSettings, bool), String> {
    let detail = get_gist(client, token, &state.gist_id, "Failed to pull gist").await?;
    let file = detail
        .files
        .get(BACKUP_FILE_NAME)
        .ok_or("Backup file not found in the synced gist")?;
    let content = full_gist_content(client, token, file).await?;
    let backup: crate::backup::AppBackup =
        serde_json::from_str(&content).map_err(|e| e.to_string())?;
    let owner = detail.owner.as_ref().map(|o| o.login.as_str());
    let me = if is_trusted(&state, None, None) { None } else { signed_in_login(client, token).await };
    let trusted = is_trusted(&state, owner, me.as_deref());
    let settings = crate::backup::apply_app_backup(app, backup, trusted)?;
    record_pull(&sync_state_file(app)?, state, detail.updated_at.as_deref(), trusted);
    let _ = save_link(&sync_state_file(app)?, &mut PENDING_LINK.lock().unwrap_or_else(|e| e.into_inner()), "");
    Ok((settings, trusted))
}

pub async fn gist_sync_pull(app: AppHandle) -> Result<crate::models::AppSettings, String> {
    let token = github_token(&app).ok_or(
        "No GitHub token found. Add one in Settings → Git or sign in with Git auth.",
    )?;
    let client = client()?;
    let state = restore_state(&app, &client, &token).await?;
    let (settings, trusted) = restore_from(&app, &client, &token, state).await?;
    // No automatic scans for someone else's backup: the paths in it are not the user's.
    if !trusted {
        return Ok(settings);
    }

    let scan_depth = settings.scan_depth;
    let project_dirs = settings.project_scan_dirs.clone();
    let version_dirs = settings.version_scan_dirs.clone();
    let template_dir = settings.template_scan_dir.clone();
    let app2 = app.clone();
    let _ = tokio::task::spawn_blocking(move || {
        if !project_dirs.is_empty() {
            let _ = crate::scan::scan_for_projects_blocking(
                app2.clone(),
                project_dirs,
                scan_depth,
                false,
            );
        }
        if !version_dirs.is_empty() {
            let _ = crate::scan::scan_for_versions_blocking(app2.clone(), version_dirs, scan_depth);
        }
        if template_dir.is_some() {
            let _ = crate::templates::sync_templates_with_scan_dir_blocking(&app2);
        }
    })
    .await;

    Ok(settings)
}

fn gist_id_from_input(input: &str) -> Result<String, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Gist URL or ID cannot be empty".into());
    }
    let is_id = |s: &str| s.len() >= 5 && s.chars().all(|c| c.is_ascii_alphanumeric());
    let lower = trimmed.to_ascii_lowercase();
    let path = ["https://gist.github.com/", "http://gist.github.com/"]
        .iter()
        .find(|p| lower.starts_with(*p))
        .map(|p| &trimmed[p.len()..]);
    if let Some(path) = path {
        let path = path.split(['?', '#']).next().unwrap_or("");
        let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        // `user/id[/raw/...]`, or just `id`. A bare id first (hex or digits) wins over a user name.
        let id = match segments.as_slice() {
            [] => None,
            [only] => Some(*only),
            [first, second, ..] => {
                if first.len() >= 20 && first.chars().all(|c| c.is_ascii_hexdigit()) {
                    Some(*first)
                } else {
                    Some(*second)
                }
            }
        };
        if let Some(id) = id.filter(|id| is_id(id)) {
            return Ok(id.to_string());
        }
    } else if is_id(trimmed) {
        return Ok(trimmed.to_string());
    }
    Err("Invalid gist reference. Paste a full GitHub gist URL \
         (https://gist.github.com/...) or a gist ID."
        .into())
}

pub async fn gist_sync_pull_by_url(
    app: AppHandle,
    gist_url: String,
) -> Result<crate::models::AppSettings, String> {
    let token = github_token(&app).ok_or(
        "No GitHub token found. Add one in Settings → Git or sign in with Git auth.",
    )?;
    let gist_id = gist_id_from_input(&gist_url)?;
    let client = client()?;
    let file = sync_state_file(&app)?;
    let mut pasted = None;
    save_link(&file, &mut pasted, &gist_id)?;
    let state = pasted.ok_or("Gist URL or ID cannot be empty")?;
    let (settings, _) = restore_from(&app, &client, &token, state).await?;

    // No automatic scans here: the paths came from a gist the user pasted.
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gist_files(names: &[&str]) -> HashMap<String, serde_json::Value> {
        names
            .iter()
            .map(|name| (name.to_string(), serde_json::Value::Null))
            .collect()
    }

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("godothub-sync-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("gist-sync.json")
    }

    fn state(json: &str) -> SyncState {
        serde_json::from_str(json).unwrap()
    }

    const PUSHED: &str = r#"{"gist_id":"mine11","gist_url":"u","pushed_at":"2026-03-01T10:00:00+00:00"}"#;
    const PASTED: &str = r#"{"gist_id":"their1","gist_url":"u","pushed_at":""}"#;

    #[test]
    fn a_pasted_link_is_not_saved_until_it_is_restored() {
        let file = scratch();
        std::fs::write(&file, PUSHED).unwrap();
        let mut pending = None;
        save_link(&file, &mut pending, "https://gist.github.com/their1").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), PUSHED, "Cancel then Push must not reach the pasted gist");
        assert_eq!(restore_target(&file, &pending).unwrap().gist_id, "their1");
        save_link(&file, &mut pending, "").unwrap();
        assert_eq!(restore_target(&file, &pending).unwrap().gist_id, "mine11");
    }

    #[test]
    fn only_your_own_backup_is_trusted() {
        let file = scratch();
        let mut pending = None;
        save_link(&file, &mut pending, "their1").unwrap();
        let pasted = restore_target(&file, &pending).unwrap();
        assert!(!is_trusted(&pasted, Some("them"), Some("me")));
        assert!(!is_trusted(&pasted, None, None));
        assert!(is_trusted(&pasted, Some("Me"), Some("me")), "your own gist pasted on a new computer");
        assert!(is_trusted(&state(PUSHED), None, None), "a backup pushed before this was recorded");
        assert!(!is_trusted(&state(PASTED), None, None), "a link pasted before this was recorded");
        // Pasting the link of the backup already in use keeps it trusted.
        std::fs::write(&file, PUSHED).unwrap();
        save_link(&file, &mut pending, "mine11").unwrap();
        assert!(is_trusted(&restore_target(&file, &pending).unwrap(), None, None));
    }

    #[test]
    fn a_push_does_not_overwrite_a_newer_cloud_backup() {
        let synced = state(r#"{"gist_id":"a","gist_url":"u","pushed_at":"","synced_at":"2026-03-01T10:00:00Z"}"#);
        assert!(check_push(&synced, Some("2026-03-01T10:00:00Z")).is_ok());
        assert!(check_push(&synced, Some("2026-03-01T10:00:01Z")).is_err());
        assert!(check_push(&synced, None).is_err());
        let found = state(r#"{"gist_id":"a","gist_url":"u","pushed_at":"2026-03-01T10:00:00Z","synced_at":""}"#);
        assert!(check_push(&found, Some("2026-03-01T10:00:00Z")).is_err(), "seen but never pulled");
        // Older files only have the local clock, which may run a little behind GitHub's.
        assert!(check_push(&state(PUSHED), Some("2026-03-01T10:02:00Z")).is_ok());
        assert!(check_push(&state(PUSHED), Some("2026-03-02T10:00:00Z")).is_err());
        // An older version also saved a backup it had only found, with GitHub's own time.
        let seen = state(r#"{"gist_id":"a","gist_url":"u","pushed_at":"2026-03-01T10:00:00Z"}"#);
        assert!(check_push(&seen, Some("2026-03-01T10:00:00Z")).is_err());
        assert!(check_push(&state(PASTED), Some("2026-03-01T10:00:00Z")).is_err());
    }

    #[test]
    fn pulling_allows_the_next_push() {
        let file = scratch();
        std::fs::write(&file, PUSHED).unwrap();
        record_pull(&file, state(PUSHED), Some("2026-03-02T10:00:00Z"), true);
        let after: SyncState = persist::read_json_opt(&file).unwrap();
        assert!(check_push(&after, Some("2026-03-02T10:00:00Z")).is_ok());
        assert_eq!(after.synced_at.as_deref(), Some("2026-03-02T10:00:00Z"));
    }

    #[test]
    fn detects_gist_holding_the_backup_file() {
        assert!(is_backup_gist(
            Some("something else"),
            &gist_files(&[BACKUP_FILE_NAME])
        ));
    }

    #[test]
    fn detects_gist_by_backup_description() {
        assert!(is_backup_gist(
            Some(GIST_DESCRIPTION),
            &gist_files(&["notes.md"])
        ));
    }

    #[test]
    fn ignores_unrelated_gists() {
        assert!(!is_backup_gist(Some("dotfiles"), &gist_files(&["vimrc"])));
        assert!(!is_backup_gist(None, &gist_files(&[])));
    }

    const GIST_LISTING: &str = r#"[
        {
            "id": "aa11",
            "html_url": "https://gist.github.com/user/aa11",
            "description": "dotfiles",
            "updated_at": "2026-10-14T13:48:26Z",
            "files": { "vimrc": { "filename": "vimrc", "type": "text/plain", "size": 120 } }
        },
        {
            "id": "oldbackup",
            "html_url": "https://gist.github.com/user/oldbackup",
            "description": "GodotHub workspace backup",
            "updated_at": "2026-08-01T10:00:00Z",
            "files": { "godothub-workspace-backup.json": { "filename": "godothub-workspace-backup.json", "size": 4096 } }
        },
        {
            "id": "renamedbackup",
            "html_url": "https://gist.github.com/user/renamedbackup",
            "description": "GodotHub workspace backup",
            "updated_at": "2026-10-13T09:30:00Z",
            "files": { "renamed-backup.json": { "filename": "renamed-backup.json", "size": 4096 } }
        },
        {
            "id": "newbackup",
            "html_url": "https://gist.github.com/user/newbackup",
            "description": null,
            "updated_at": "2026-10-12T08:15:00Z",
            "files": { "godothub-workspace-backup.json": { "filename": "godothub-workspace-backup.json", "size": 5120 } }
        },
        {
            "id": "notes",
            "html_url": "https://gist.github.com/user/notes",
            "description": null,
            "updated_at": "2026-10-14T00:00:00Z",
            "files": { "notes.md": { "filename": "notes.md", "size": 10 } }
        }
    ]"#;

    #[test]
    fn picks_the_newest_backup_from_a_gist_listing() {
        let listing: Vec<GistSummary> = serde_json::from_str(GIST_LISTING).unwrap();
        let picked = pick_backup_gist(listing).unwrap();
        assert_eq!(picked.id, "newbackup");
        assert_eq!(picked.html_url, "https://gist.github.com/user/newbackup");
        assert_eq!(picked.updated_at.as_deref(), Some("2026-10-12T08:15:00Z"));
    }

    #[test]
    fn picks_nothing_when_no_gist_looks_like_a_backup() {
        let listing: Vec<GistSummary> = serde_json::from_str(
            r#"[{ "id": "x", "html_url": "https://gist.github.com/user/x", "files": {} }]"#,
        )
        .unwrap();
        assert!(pick_backup_gist(listing).is_none());
        assert!(pick_backup_gist(Vec::new()).is_none());
    }

    #[test]
    fn parses_gist_references() {
        assert_eq!(
            gist_id_from_input("https://gist.github.com/RykoTheDev/abc123def456").unwrap(),
            "abc123def456"
        );
        assert_eq!(
            gist_id_from_input("  https://gist.github.com/abc123def456  ").unwrap(),
            "abc123def456"
        );
        assert_eq!(gist_id_from_input("abc123def456").unwrap(), "abc123def456");
        assert_eq!(
            gist_id_from_input("https://gist.github.com/me/abc123def456?x=1#file-a").unwrap(),
            "abc123def456"
        );
        assert_eq!(
            gist_id_from_input("https://gist.github.com/me/abc123def456/raw/file.json").unwrap(),
            "abc123def456"
        );
        assert_eq!(
            gist_id_from_input("https://gist.github.com/0123456789abcdef0123456789abcdef/raw").unwrap(),
            "0123456789abcdef0123456789abcdef"
        );
        assert!(gist_id_from_input("   ").is_err());
        assert!(gist_id_from_input("https://example.com/not-a-gist").is_err());
    }
}
