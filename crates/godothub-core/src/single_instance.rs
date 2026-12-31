use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use interprocess::local_socket::{prelude::*, GenericNamespaced, ListenerOptions, Stream};

fn socket_name() -> String {
    let full = crate::system::get_os_username().unwrap_or_default();
    let mut user: String = full.chars().filter(char::is_ascii_alphanumeric).collect();
    // Stripping alone would give "" to every user whose name has no ASCII letters, so they
    // would share one socket. A hash of the real name keeps them apart.
    if !full.is_ascii() {
        let hash = full.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3));
        user.push_str(&format!("{hash:016x}"));
    }
    format!("{}.{user}.sock", crate::APP.single_instance_key)
}

fn forward_to(name: &str, args: &[String]) -> bool {
    let Ok(name) = name.to_ns_name::<GenericNamespaced>() else {
        return false;
    };
    let Ok(mut stream) = Stream::connect(name) else {
        return false;
    };
    allow_foreground_handoff();
    let Ok(payload) = serde_json::to_string(args) else {
        return false;
    };
    stream
        .write_all(payload.as_bytes())
        .and_then(|()| stream.write_all(b"\n"))
        .and_then(|()| stream.flush())
        .is_ok()
}

fn listen_on<F>(name: &str, on_args: F) -> Result<(), String>
where
    F: Fn(Vec<String>) + Send + Sync + 'static,
{
    // `try_overwrite` also steals the socket of a live instance, so another launch that got here
    // first must be left alone.
    // After a relaunch the old instance is still shutting down; give it a moment instead of giving up.
    let mut waited = 0;
    while instance_alive(name) {
        if waited >= 60 {
            return Err("Another instance is already listening".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
        waited += 1;
    }
    let ns_name = name.to_ns_name::<GenericNamespaced>().map_err(|e| e.to_string())?;
    let listener = ListenerOptions::new()
        .name(ns_name)
        .try_overwrite(true)
        .create_sync()
        .map_err(|e| e.to_string())?;
    std::thread::Builder::new()
        .name("godothub-single-instance".into())
        .spawn(move || {
            let on_args = std::sync::Arc::new(on_args);
            for connection in listener.incoming().filter_map(Result::ok) {
                // One thread per client, so a client that connects and says nothing cannot block the rest.
                let on_args = on_args.clone();
                let _ = std::thread::Builder::new().name("godothub-single-instance-client".into()).spawn(move || {
                    let mut line = String::new();
                    // Arguments are a short JSON line; anything bigger is not a client of ours.
                    let mut reader = BufReader::new(std::io::Read::take(connection, 1 << 20));
                    if reader.read_line(&mut line).is_err() {
                        return;
                    }
                    if let Ok(args) = serde_json::from_str::<Vec<String>>(line.trim()) {
                        on_args(args);
                    }
                });
            }
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub const RELAUNCH_ENV: &str = "GODOTHUB_RELAUNCH_FROM";

const RELAUNCH_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

fn instance_alive(name: &str) -> bool {
    let Ok(name) = name.to_ns_name::<GenericNamespaced>() else {
        return false;
    };
    Stream::connect(name).is_ok()
}

fn wait_for_previous_instance(name: &str) {
    let deadline = std::time::Instant::now() + RELAUNCH_WAIT;
    while instance_alive(name) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

pub fn forward_to_running_instance(args: &[String]) -> bool {
    let name = socket_name();
    if std::env::var_os(RELAUNCH_ENV).is_some() {
        std::env::remove_var(RELAUNCH_ENV);
        RELAUNCHED.store(true, Ordering::SeqCst);
        wait_for_previous_instance(&name);
        return false;
    }
    forward_to(&name, args)
}

pub fn relaunch(args: &[String]) -> Result<(), String> {
    let exe = crate::install_mode::launch_executable().map_err(|e| e.to_string())?;
    let mut command = std::process::Command::new(exe);
    crate::terminal::sanitize_child_env(&mut command);
    command
        .args(args)
        .env(RELAUNCH_ENV, std::process::id().to_string())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[derive(Debug, PartialEq, Eq)]
pub enum Claim {
    /// This process is the app and now listens for later launches.
    Primary,
    /// Another instance took the arguments; this process should end.
    Forwarded,
}

/// Set by a relaunch, which must wait for the old instance rather than hand over to it.
static RELAUNCHED: AtomicBool = AtomicBool::new(false);

/// Decides atomically which of two quick launches is the app: a file lock held for the life of the
/// process. The other one hands its arguments over once the first is listening.
fn claim_on<F>(name: &str, lock: &std::path::Path, args: &[String], on_args: F) -> Result<Claim, String>
where
    F: Fn(Vec<String>) + Send + Sync + 'static,
{
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock)
        .map_err(|e| e.to_string())?;
    let relaunched = RELAUNCHED.load(Ordering::SeqCst);
    let mut waited = 0;
    loop {
        match file.try_lock() {
            Err(std::fs::TryLockError::WouldBlock) => {
                if !relaunched && forward_to(name, args) {
                    return Ok(Claim::Forwarded);
                }
            }
            // Locked by us, or a file system without locks.
            _ => {
                if !relaunched && forward_to(name, args) {
                    return Ok(Claim::Forwarded);
                }
                listen_on(name, on_args)?;
                // Kept open, and so locked, until the process ends.
                std::mem::forget(file);
                return Ok(Claim::Primary);
            }
        }
        if waited >= 60 {
            return Err("Another instance is already listening".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
        waited += 1;
    }
}

pub fn claim_instance<F>(args: &[String], on_args: F) -> Result<Claim, String>
where
    F: Fn(Vec<String>) + Send + Sync + 'static,
{
    let name = socket_name();
    let lock = std::env::temp_dir().join(format!("{name}.lock"));
    claim_on(&name, &lock, args, on_args)
}

#[cfg(windows)]
fn allow_foreground_handoff() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }
}

#[cfg(not(windows))]
fn allow_foreground_handoff() {}

#[no_mangle]
pub extern "C" fn godothub_forward_to_running_instance() -> bool {
    let args: Vec<String> = std::env::args().collect();
    std::panic::catch_unwind(|| forward_to_running_instance(&args)).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn a_second_launch_forwards_its_arguments() {
        let name = format!("godothub-test-{}.sock", uuid::Uuid::new_v4().simple());
        assert!(!forward_to(&name, &["nobody listening".into()]));

        let (tx, rx) = mpsc::channel();
        listen_on(&name, move |args| {
            let _ = tx.send(args);
        })
        .unwrap();

        let args = vec!["GodotHub Beta".to_string(), "--open-project=abc".to_string()];
        assert!(forward_to(&name, &args));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), args);
        assert!(forward_to(&name, &["again".into()]));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), vec!["again".to_string()]);
    }

    #[test]
    fn a_relaunched_instance_waits_instead_of_forwarding() {
        let name = format!("godothub-relaunch-test-{}.sock", std::process::id());
        let (tx, rx) = mpsc::channel();
        listen_on(&name, move |args| {
            let _ = tx.send(args);
        })
        .unwrap();
        assert!(instance_alive(&name));
        let started = std::time::Instant::now();
        let other = format!("{name}.gone");
        wait_for_previous_instance(&other);
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
    }

    #[test]
    fn a_launch_racing_the_first_one_forwards_instead_of_listening() {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let name = format!("godothub-claim-test-{id}.sock");
        let lock_path = std::env::temp_dir().join(format!("{name}.lock"));
        // The first launch holds the claim but is not listening yet.
        let first = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&lock_path).unwrap();
        first.lock().unwrap();

        let (claim_name, claim_lock) = (name.clone(), lock_path.clone());
        let second = std::thread::spawn(move || claim_on(&claim_name, &claim_lock, &["--open-project=x".into()], |_| {}));
        std::thread::sleep(Duration::from_millis(500));
        let finished_early = second.is_finished();

        let (tx, rx) = mpsc::channel();
        if !finished_early {
            listen_on(&name, move |args| {
                let _ = tx.send(args);
            })
            .unwrap();
        }
        let outcome = second.join().unwrap();
        assert!(!finished_early, "the second launch did not wait for the first");
        assert_eq!(outcome, Ok(Claim::Forwarded));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), vec!["--open-project=x".to_string()]);
        drop(first);
        let _ = std::fs::remove_file(lock_path);
    }

    #[test]
    fn socket_is_named_after_the_app() {
        assert!(socket_name().starts_with("Ryko.GodotHub."));
        assert!(socket_name().ends_with(".sock"));
    }
}
