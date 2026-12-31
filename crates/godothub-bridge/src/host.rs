use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use flutter_rust_bridge::frb;
use godothub_core::{AppHandle, EventSink, Host, Paths};
use serde_json::value::RawValue;

use crate::api::error::CoreError;

static APP: OnceLock<AppHandle> = OnceLock::new();
static MAIN_WINDOW_VISIBLE: AtomicBool = AtomicBool::new(true);
const EXIT_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

pub fn set_main_window_visible(visible: bool) {
    MAIN_WINDOW_VISIBLE.store(visible, Ordering::SeqCst);
}

#[frb(opaque)]
pub struct FlutterHost;

impl EventSink for FlutterHost {
    fn emit(&self, event: &str, payload: &RawValue) {
        crate::api::events::dispatch(event, payload.get());
    }
}

pub const SHOW_MAIN_WINDOW_EVENT: &str = "host:show-main-window";
pub const HIDE_MAIN_WINDOW_EVENT: &str = "host:hide-main-window";
pub const REFRESH_MENUS_EVENT: &str = "host:refresh-menus";
pub const EXIT_APP_EVENT: &str = "host:exit-app";

impl Host for FlutterHost {
    fn show_main_window(&self) {
        set_main_window_visible(true);
        crate::api::events::dispatch(SHOW_MAIN_WINDOW_EVENT, "null");
    }
    fn hide_main_window(&self) {
        set_main_window_visible(false);
        crate::api::events::dispatch(HIDE_MAIN_WINDOW_EVENT, "null");
    }
    fn exit(&self, code: i32) {
        crate::api::events::dispatch(EXIT_APP_EVENT, "null");
        std::thread::spawn(move || {
            std::thread::sleep(EXIT_GRACE);
            std::process::exit(code);
        });
    }
    fn refresh_menus(&self) {
        crate::api::events::dispatch(REFRESH_MENUS_EVENT, "null");
    }
    fn main_window_visible(&self) -> Option<bool> {
        Some(MAIN_WINDOW_VISIBLE.load(Ordering::SeqCst))
    }
}

pub fn start(paths: Paths, single_instance: bool) -> Result<(), CoreError> {
    if APP.get().is_some() {
        return Ok(());
    }
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        godothub_core::runtime::set(handle);
    }
    let host = Arc::new(FlutterHost);
    let app = APP.get_or_init(|| AppHandle::new(paths, host.clone(), host));
    // Claimed before startup touches any data, so a second launch never does.
    if single_instance {
        let events = app.clone();
        let args: Vec<String> = std::env::args().collect();
        match godothub_core::single_instance::claim_instance(&args, move |args| {
            let _ = events.emit("app:second-instance", args);
        }) {
            Ok(godothub_core::single_instance::Claim::Forwarded) => std::process::exit(0),
            Ok(godothub_core::single_instance::Claim::Primary) => {}
            Err(error) => eprintln!("single instance listener unavailable: {error}"),
        }
    }
    godothub_core::startup::initialize(app);
    godothub_core::runtime::spawn(godothub_core::startup::background_tasks(app.clone()));
    Ok(())
}

pub fn app() -> Result<AppHandle, CoreError> {
    APP.get()
        .cloned()
        .ok_or_else(|| CoreError::from("The core has not been started"))
}
