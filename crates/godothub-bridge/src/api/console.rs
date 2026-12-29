#[allow(unused_imports)]
use std::collections::HashMap;
#[allow(unused_imports)]
use super::types::*;
use super::error::CoreError;
use crate::host::app;

pub async fn get_project_console(id: String, since: Option<u64>) -> Result<ConsoleSnapshot, CoreError> {
    let app = app()?;
    Ok(crate::lane::serial(move || godothub_core::console::get_project_console(app, id, since)).await)
}

pub struct CrashLog {
    pub log: String,
    pub errors: String,
}

/// The redacted output of the run that just crashed in the in-app console.
pub async fn get_crash_log(id: String) -> Result<CrashLog, CoreError> {
    let app = app()?;
    let log = crate::lane::serial(move || godothub_core::console::crash_log(&app, &id)).await;
    Ok(CrashLog { log: log.log, errors: log.errors })
}

pub async fn clear_project_console(id: String) -> Result<(), CoreError> {
    let app = app()?;
    crate::lane::serial(move || godothub_core::console::clear_project_console(app, id)).await;
    Ok(())
}
