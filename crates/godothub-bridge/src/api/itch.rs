#[allow(unused_imports)]
use super::types::*;
use super::error::CoreError;
use crate::host::app;

pub async fn find_butler(chosen: Option<String>) -> Option<String> {
    crate::lane::serial(move || godothub_core::itch::find_butler(chosen.as_deref()).map(|path| path.to_string_lossy().into_owned())).await
}

pub async fn preview_itch_upload(run_id: String) -> Result<ItchPreview, CoreError> {
    let app = app()?;
    crate::lane::serial(move || godothub_core::itch::preview(app, run_id)).await.map_err(CoreError::from)
}

pub async fn push_export_to_itch(run_id: String, target: String, channel: String, version: Option<String>) -> Result<String, CoreError> {
    let app = app()?;
    crate::lane::serial(move || godothub_core::itch::push(app, run_id, target, channel, version)).await.map_err(CoreError::from)
}
