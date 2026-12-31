use std::ffi::OsStr;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
use crate::terminal::CREATE_NO_WINDOW;

use crate::error::{AppError, AppResult};

static CREDENTIAL_STORE: OnceLock<Option<PathBuf>> = OnceLock::new();

pub fn set_credential_store(path: PathBuf) {
    let _ = CREDENTIAL_STORE.set(Some(path));
}

fn credential_store_arg() -> Option<String> {
    let path = CREDENTIAL_STORE.get().and_then(|o| o.as_ref())?;
    if !path.exists() {
        return None;
    }
    let escaped = path
        .display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('\"', "\\\"");
    Some(format!("store --file=\"{}\"", escaped))
}

pub fn git_command() -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new("git");
    crate::terminal::sanitize_child_env(&mut cmd);
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.env("LC_ALL", "C");
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    if let Some(helper) = credential_store_arg() {
        cmd.arg("-c");
        cmd.arg(format!("credential.helper={}", helper));
    }
    cmd
}

/// A git command whose path arguments are taken literally (no `*`, `[`, `:(...)` magic), so a file named `a [1].tscn`
/// means that file. `check-ignore` is the exception: it refuses to run with literal pathspecs.
fn literal_command<I, S>(args: I) -> Command
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut cmd = git_command();
    let mut any_ignore_check = false;
    let mut runs_hooks = false;
    let mut skip_next = false;
    let mut seen_subcommand = false;
    for a in args {
        any_ignore_check |= a.as_ref() == "check-ignore";
        // The first word that is not an option (or the value of `-c`) is the git command. User hooks inherit
        // our environment, so commands that run them must not get a variable that changes how hooks use paths.
        if !seen_subcommand {
            let word = a.as_ref().to_string_lossy();
            if skip_next {
                skip_next = false;
            } else if word == "-c" || word == "-C" {
                skip_next = true;
            } else if !word.starts_with('-') {
                seen_subcommand = true;
                runs_hooks = matches!(word.as_ref(), "commit" | "push" | "pull" | "merge" | "rebase" | "cherry-pick" | "revert" | "checkout" | "switch");
            }
        }
        cmd.arg(a);
    }
    if !any_ignore_check && !runs_hooks {
        cmd.env("GIT_LITERAL_PATHSPECS", "1");
    }
    cmd
}

pub fn git_cmd<I, S>(working_dir: &str, args: I) -> AppResult<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = literal_command(args).current_dir(working_dir).output()?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(AppError::Message(stderr));
    }

    Ok(String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_string())
}

pub fn git_raw<I, S>(working_dir: &str, args: I) -> AppResult<std::process::Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    literal_command(args)
        .current_dir(working_dir)
        .output()
        .map_err(AppError::from)
}

/// How long a command that talks to a server may print nothing before it is taken for dead. Minutes, because a sign-in
/// window, a hook or a checkout can be quiet for a long time.
pub(crate) const NETWORK_IDLE: Duration = Duration::from_secs(300);

pub(crate) fn silent_error(idle: Duration) -> String {
    format!("Git did not answer for {} seconds, so it was stopped. Check the connection and try again.", idle.as_secs())
}

/// Runs a command that talks to a server, and stops it with everything it started once it has printed nothing for
/// `idle`. Callers pass `--progress`, so a slow transfer keeps printing. The flag says the command was stopped, and the
/// progress lines are left out of stderr.
pub(crate) fn run_network(mut cmd: Command, idle: Duration) -> std::io::Result<(Output, bool)> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    {
        // Its own process group, so that stopping it stops ssh and the other helpers too.
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    }
    let mut child = cmd.spawn()?;
    let heard = Arc::new(Mutex::new(Instant::now()));
    let drain = |mut pipe: Box<dyn Read + Send>| {
        let text = Arc::new(Mutex::new(Vec::new()));
        let (kept, heard) = (text.clone(), heard.clone());
        let reader = std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n @ 1..) = pipe.read(&mut buf) {
                kept.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(&buf[..n]);
                *heard.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
            }
        });
        (reader, text)
    };
    let out = drain(Box::new(child.stdout.take().expect("stdout is piped")));
    let err = drain(Box::new(child.stderr.take().expect("stderr is piped")));

    let mut timed_out = false;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if heard.lock().unwrap_or_else(|e| e.into_inner()).elapsed() >= idle {
            timed_out = true;
            crate::precommit::kill_tree(&mut child);
            break child.wait()?;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    // A helper left running (a credential cache, a shared ssh connection) may hold the pipes open: do not wait for it.
    let grace = Instant::now();
    while !(out.0.is_finished() && err.0.is_finished()) && grace.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let take = |text: &Mutex<Vec<u8>>| std::mem::take(&mut *text.lock().unwrap_or_else(|e| e.into_inner()));
    let output = Output { status, stdout: take(&out.1), stderr: without_progress(&take(&err.1)) };
    Ok((output, timed_out))
}

/// Keeps what a terminal would be left showing of each line, without the progress counters.
fn without_progress(stderr: &[u8]) -> Vec<u8> {
    String::from_utf8_lossy(stderr)
        .lines()
        .filter_map(|line| line.rsplit('\r').find(|part| !part.trim().is_empty()))
        .filter(|line| !line.contains("% ("))
        .collect::<Vec<_>>()
        .join("\n")
        .into_bytes()
}

/// `git_raw` for a command that talks to a server. `Err` when it could not run or was stopped for silence.
pub(crate) fn network_raw<I, S>(working_dir: &str, args: I, idle: Duration) -> Result<Output, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut cmd = literal_command(args);
    cmd.current_dir(working_dir);
    match run_network(cmd, idle).map_err(|e| e.to_string())? {
        (_, true) => Err(silent_error(idle)),
        (output, false) => Ok(output),
    }
}

/// `git_cmd` for a command that talks to a server.
pub(crate) fn network_cmd<I, S>(working_dir: &str, args: I, idle: Duration) -> Result<String, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = network_raw(working_dir, args, idle)?;
    if !output.status.success() {
        return Err(output_stderr(&output).trim().to_string());
    }
    Ok(output_stdout(&output).trim_end().to_string())
}

pub fn output_stdout(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

pub fn output_stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}
