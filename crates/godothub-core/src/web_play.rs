//! A loopback-only static file server, so a Web export can be played in the
//! browser. It serves one export folder at a time and lives in this process,
//! so closing the app closes it too.

use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, MutexGuard, PoisonError,
};
use std::thread::JoinHandle;
use std::time::Duration;

const MAX_HEADER_BYTES: usize = 32 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(30);

struct Site {
    root: PathBuf,
    entry: String,
    port: u16,
    stop: Arc<AtomicBool>,
}

struct Server {
    site: Arc<Site>,
    accept: Option<JoinHandle<()>>,
}

impl Server {
    /// `entry` is the file inside `folder` that answers `/`.
    fn start(folder: &Path, entry: &str) -> io::Result<Self> {
        let root = crate::resolve::canonical_plain(folder)?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let site = Arc::new(Site {
            root,
            entry: entry.into(),
            port,
            stop: Arc::default(),
        });
        let shared = site.clone();
        let accept = std::thread::Builder::new()
            .name("web-play".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if shared.stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(stream) = stream else {
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    };
                    // One thread each: browsers hold idle connections open, which must not stall the others.
                    let site = shared.clone();
                    let _ = std::thread::Builder::new().spawn(move || {
                        let _ = handle(stream, &site);
                    });
                }
            })?;
        Ok(Self {
            site,
            accept: Some(accept),
        })
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}/", self.site.port)
    }

    fn serves(&self, folder: &Path, entry: &str) -> bool {
        self.site.entry == entry
            && crate::resolve::canonical_plain(folder).is_ok_and(|root| root == self.site.root)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.site.stop.store(true, Ordering::SeqCst);
        // Unblock `accept`; the listener closes when its thread returns.
        if TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, self.site.port))).is_ok() {
            if let Some(thread) = self.accept.take() {
                let _ = thread.join();
            }
        }
    }
}

static ACTIVE: Mutex<Option<Server>> = Mutex::new(None);

fn active() -> MutexGuard<'static, Option<Server>> {
    ACTIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Serves `folder` and returns the address to open. A server for another
/// export is stopped first; one already serving this export is reused.
pub fn start(folder: &Path, entry: &str) -> Result<String, String> {
    let mut slot = active();
    if let Some(server) = slot.as_ref().filter(|server| server.serves(folder, entry)) {
        return Ok(server.url());
    }
    *slot = None;
    let server = Server::start(folder, entry)
        .map_err(|e| format!("Could not start the local web server: {e}"))?;
    let url = server.url();
    *slot = Some(server);
    Ok(url)
}

pub fn serves(folder: &Path, entry: &str) -> bool {
    active()
        .as_ref()
        .is_some_and(|server| server.serves(folder, entry))
}

pub fn stop() {
    *active() = None;
}

fn handle(mut stream: TcpStream, site: &Site) -> io::Result<()> {
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let mut request = Vec::new();
    let mut chunk = [0; 4096];
    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            return Ok(());
        }
        request.extend_from_slice(&chunk[..read]);
        if request.len() > MAX_HEADER_BYTES {
            return refuse(&mut stream, "431 Request Header Fields Too Large", false);
        }
    }
    if site.stop.load(Ordering::SeqCst) {
        return Ok(());
    }
    let request = String::from_utf8_lossy(&request);
    let mut lines = request.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (method, target) = (
        first.next().unwrap_or_default(),
        first.next().unwrap_or_default(),
    );
    let head = method == "HEAD";

    // A page on another name that resolves to 127.0.0.1 sends its own Host.
    let mut hosts = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.eq_ignore_ascii_case("host"))
        .map(|(_, value)| value.trim());
    let host_ok = match (hosts.next(), hosts.next()) {
        (Some(host), None) => host.rsplit_once(':').is_some_and(|(name, port)| {
            (name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost"))
                && port == site.port.to_string()
        }),
        _ => false,
    };
    if !host_ok {
        return refuse(&mut stream, "403 Forbidden", head);
    }
    if method != "GET" && !head {
        return refuse(&mut stream, "405 Method Not Allowed", false);
    }
    let Some(path) = resolve(&site.root, &site.entry, target) else {
        return refuse(&mut stream, "404 Not Found", head);
    };
    let Ok((file, length)) =
        File::open(&path).and_then(|file| file.metadata().map(|m| (file, m.len())))
    else {
        return refuse(&mut stream, "404 Not Found", head);
    };
    write_head(&mut stream, "200 OK", content_type(&path), length)?;
    if !head {
        io::copy(&mut file.take(length), &mut stream)?;
    }
    Ok(())
}

/// The file a request target names, only if it is inside `root` once links are
/// followed.
fn resolve(root: &Path, entry: &str, target: &str) -> Option<PathBuf> {
    let raw = target.split(['?', '#']).next()?.strip_prefix('/')?;
    let decoded = percent_decode(raw)?;
    let mut path = root.to_path_buf();
    if decoded.is_empty() {
        path.push(entry);
    } else {
        for part in decoded.split('/') {
            // A leading dot covers `.`, `..` and hidden files such as `.git`;
            // `\` and `:` are separators, drives or streams on Windows.
            if part.is_empty() || part.starts_with('.') || part.contains(['\\', ':', '\0']) {
                return None;
            }
            path.push(part);
        }
    }
    let real = crate::resolve::canonical_plain(&path).ok()?;
    // Checked again on the real name: a short name such as `ENV~1`, or a link, can name a hidden file.
    let hidden = real
        .strip_prefix(root)
        .ok()?
        .iter()
        .any(|part| part.to_string_lossy().starts_with('.'));
    (!hidden && real.is_file()).then_some(real)
}

fn percent_decode(text: &str) -> Option<String> {
    let mut bytes = text.bytes();
    let mut out = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            out.push((high * 16 + low) as u8);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).ok()
}

fn content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "wasm" => "application/wasm",
        "png" => "image/png",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        _ => "application/octet-stream",
    }
}

/// Godot's threaded Web builds need the page to be cross-origin isolated.
fn write_head(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    length: u64,
) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {length}\r\n\
         Cross-Origin-Opener-Policy: same-origin\r\n\
         Cross-Origin-Embedder-Policy: require-corp\r\n\
         Cross-Origin-Resource-Policy: same-origin\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Cache-Control: no-store\r\n\
         Connection: close\r\n\r\n"
    )
}

fn refuse(stream: &mut TcpStream, status: &str, head: bool) -> io::Result<()> {
    write_head(
        stream,
        status,
        "text/plain; charset=utf-8",
        status.len() as u64,
    )?;
    if !head {
        stream.write_all(status.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);
    impl Fixture {
        /// `site/` is the export folder; `secret.txt` sits next to it.
        fn new() -> Self {
            let dir = std::env::temp_dir()
                .join(format!("godothub-web-play-test-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(dir.join("site/sub")).unwrap();
            for (name, body) in [
                ("secret.txt", "secret"),
                ("site/My Game.html", "<html>"),
                ("site/game.wasm", "wasm"),
                ("site/game.js", "js"),
                ("site/game.pck", "pck"),
                ("site/sub/a.txt", "nested"),
                ("site/.env", "hidden"),
            ] {
                std::fs::write(dir.join(name), body).unwrap();
            }
            Self(dir)
        }
        fn server(&self) -> Server {
            Server::start(&self.0.join("site"), "My Game.html").unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    // Raw sockets, because HTTP clients tidy `..` away before sending.
    fn send(server: &Server, request: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", server.site.port)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    fn get(server: &Server, method: &str, target: &str) -> String {
        send(
            server,
            &format!(
                "{method} {target} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n",
                server.site.port
            ),
        )
    }

    #[test]
    fn serves_export_files_with_types_and_isolation_headers() {
        let fixture = Fixture::new();
        let server = fixture.server();
        for (target, content_type, body) in [
            ("/", "text/html; charset=utf-8", "<html>"),
            (
                "/My%20Game.html?v=1#top",
                "text/html; charset=utf-8",
                "<html>",
            ),
            ("/game.wasm", "application/wasm", "wasm"),
            ("/game.js", "text/javascript; charset=utf-8", "js"),
            ("/game.pck", "application/octet-stream", "pck"),
            ("/sub/a.txt", "application/octet-stream", "nested"),
        ] {
            let response = get(&server, "GET", target);
            assert!(
                response.starts_with("HTTP/1.1 200 OK\r\n"),
                "{target}: {response}"
            );
            assert!(
                response.contains(&format!("\r\nContent-Type: {content_type}\r\n")),
                "{target}: {response}"
            );
            assert!(response.contains("\r\nCross-Origin-Opener-Policy: same-origin\r\n"));
            assert!(response.contains("\r\nCross-Origin-Embedder-Policy: require-corp\r\n"));
            assert!(
                response.ends_with(&format!("\r\n\r\n{body}")),
                "{target}: {response}"
            );
        }
        let head = get(&server, "HEAD", "/game.wasm");
        assert!(
            head.starts_with("HTTP/1.1 200 OK")
                && head.contains("Content-Length: 4\r\n")
                && head.ends_with("\r\n\r\n")
        );
    }

    #[test]
    fn refuses_traversal_hidden_files_other_methods_and_hosts() {
        let fixture = Fixture::new();
        let server = fixture.server();
        for target in [
            "/../secret.txt",
            "/%2e%2e/secret.txt",
            "/%2E%2E%2Fsecret.txt",
            "/..%5csecret.txt",
            "/..\\secret.txt",
            "/sub/..%2f..%2fsecret.txt",
            "/sub%5ca.txt",
            "/%252e%252e/secret.txt",
            "//secret.txt",
            "/C:/Windows/win.ini",
            "/game.js%00.txt",
            "/game.js%zz",
            "/.env",
            "/sub",
            "/missing.js",
            "game.js",
        ] {
            let response = get(&server, "GET", target);
            assert!(
                response.starts_with("HTTP/1.1 404 "),
                "{target}: {response}"
            );
            assert!(!response.contains("\r\n\r\nsecret"));
        }
        assert!(get(&server, "POST", "/game.js").starts_with("HTTP/1.1 405 "));
        let port = server.site.port;
        assert!(send(
            &server,
            &format!("GET /game.js HTTP/1.1\r\nhost: localhost:{port}\r\n\r\n")
        )
        .starts_with("HTTP/1.1 200 "));
        for headers in [
            String::new(),
            "Host: 127.0.0.1\r\n".into(),
            "Host: 127.0.0.1:1\r\n".into(),
            format!("Host: evil.example:{port}\r\n"),
            format!("Host: 127.0.0.1:{port}\r\nHost: evil.example\r\n"),
        ] {
            let response = send(&server, &format!("GET /game.js HTTP/1.1\r\n{headers}\r\n"));
            assert!(
                response.starts_with("HTTP/1.1 403 "),
                "{headers}: {response}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn refuses_links_that_leave_the_folder() {
        let fixture = Fixture::new();
        std::os::unix::fs::symlink(
            fixture.0.join("secret.txt"),
            fixture.0.join("site/link.txt"),
        )
        .unwrap();
        std::os::unix::fs::symlink(&fixture.0, fixture.0.join("site/out")).unwrap();
        let server = fixture.server();
        for target in ["/link.txt", "/out/secret.txt"] {
            assert!(
                get(&server, "GET", target).starts_with("HTTP/1.1 404 "),
                "{target}"
            );
        }
    }

    // Short names exist only where the volume creates them.
    #[cfg(windows)]
    #[test]
    fn refuses_short_names_of_hidden_files() {
        let fixture = Fixture::new();
        let server = fixture.server();
        assert!(get(&server, "GET", "/ENV~1").starts_with("HTTP/1.1 404 "));
    }

    /// Waits until the port can be bound again. A process that another test is
    /// starting can hold a copy of the closed listener for a moment. Binding,
    /// not connecting: a connection would wake a server that was never woken.
    fn closes(port: u16) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while TcpListener::bind(("127.0.0.1", port)).is_err() {
            if std::time::Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    #[test]
    fn keeps_one_server_and_stops_the_previous_one() {
        let fixture = Fixture::new();
        let folder = fixture.0.join("site");
        let port = |url: &str| {
            url.trim_end_matches('/')
                .rsplit(':')
                .next()
                .unwrap()
                .parse::<u16>()
                .unwrap()
        };
        let first = start(&folder, "My Game.html").unwrap();
        assert_eq!(start(&folder, "My Game.html").unwrap(), first);
        assert!(serves(&folder, "My Game.html"));
        let second = start(&folder.join("sub"), "a.txt").unwrap();
        assert!(!serves(&folder, "My Game.html"));
        // The system may hand the freed port straight back.
        if port(&first) != port(&second) {
            assert!(closes(port(&first)));
        }
        stop();
        assert!(!serves(&folder.join("sub"), "a.txt"));
        assert!(closes(port(&second)));
    }
}
