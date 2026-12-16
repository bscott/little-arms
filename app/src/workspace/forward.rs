//! Localhost links in a remote host's terminal. A program there serving on
//! localhost:5173 is only reachable on that computer, so clicking its link
//! forwards a port on this one to it with `rex forward open`, then opens the
//! link through the forward, the way Rex for Mac does. Clicking the same
//! target again reuses the forward. Forwards close when their host goes or
//! the app quits.

use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::{Child, Command};
use tokio::sync::{oneshot, watch};

/// How long `rex forward open` gets to connect and start listening; over
/// ssh that can take a while.
const START_TIMEOUT: Duration = Duration::from_secs(30);

/// The URL's scheme, lowercased, when it starts with one: letters, digits,
/// `+-.` after a first letter, then `://` (or `mailto:`). `localhost:3000`
/// has none.
pub(super) fn scheme_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once(':')?;
    let mut chars = scheme.chars();
    let valid = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    let scheme = scheme.to_ascii_lowercase();
    (valid && (rest.starts_with("//") || scheme == "mailto")).then_some(scheme)
}

/// The parts of a URL that forwarding needs.
#[derive(Debug, PartialEq)]
pub(super) struct Link {
    scheme: String,
    host: String,
    port: u16,
    /// Byte range of `host[:port]` in the URL, after any userinfo.
    authority: std::ops::Range<usize>,
}

/// A host as an IPv4 address the way a browser's URL parser reads it: one to
/// four dot-separated numbers in decimal, 0x hex or 0 octal, the last filling
/// the remaining bytes ("127.1" is 127.0.0.1). None for anything else.
fn ipv4_of(host: &str) -> Option<Ipv4Addr> {
    let host = host.strip_suffix('.').unwrap_or(host);
    let parts: Vec<&str> = host.split('.').collect();
    if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    let num = |p: &str| -> Option<u64> {
        if p.is_empty() {
            return None;
        }
        if let Some(h) = p.strip_prefix("0x").or_else(|| p.strip_prefix("0X")) {
            return if h.is_empty() { Some(0) } else { u64::from_str_radix(h, 16).ok() };
        }
        if p.len() > 1 && p.starts_with('0') {
            return u64::from_str_radix(&p[1..], 8).ok();
        }
        p.parse::<u64>().ok()
    };
    let nums: Vec<u64> = parts.iter().map(|p| num(p)).collect::<Option<_>>()?;
    let (last, head) = nums.split_last()?;
    if head.iter().any(|&n| n > 255) || *last >= 256u64.pow(5 - nums.len() as u32) {
        return None;
    }
    let mut v: u64 = *last;
    for (i, n) in head.iter().enumerate() {
        v += n << (8 * (3 - i));
    }
    Some(Ipv4Addr::from(v as u32))
}

/// A host the way a browser maps it before looking it up: fullwidth forms
/// to ASCII ("ｌocalhost"), the ideographic and other full stops to ".",
/// and lowercase. Enough for the loopback names forwarding cares about.
fn browser_host(host: &str) -> String {
    host.chars()
        .map(|c| match c {
            '\u{3002}' | '\u{ff0e}' | '\u{ff61}' => '.',
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            c => c,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

impl Link {
    /// Parse `scheme://[userinfo@]host[:port][/...]`. None for anything else.
    pub(super) fn parse(url: &str) -> Option<Link> {
        let (scheme, rest) = url.split_once("://")?;
        if scheme.is_empty() || !scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) {
            return None;
        }
        let start = scheme.len() + 3;
        let end = rest.find(['/', '?', '#']).map_or(url.len(), |i| start + i);
        let authority = &url[start..end];
        // Userinfo can hold ':' and '@'; the host starts after the last '@'.
        let host_start = authority.rfind('@').map_or(start, |i| start + i + 1);
        let hostport = &url[host_start..end];
        let (host, port) = if hostport.starts_with('[') {
            let close = hostport.find(']')?;
            let after = &hostport[close + 1..];
            let port = match after.strip_prefix(':') {
                Some(p) => Some(p),
                None if after.is_empty() => None,
                None => return None,
            };
            (&hostport[..=close], port)
        } else {
            match hostport.rsplit_once(':') {
                Some((h, p)) => (h, Some(p)),
                None => (hostport, None),
            }
        };
        // As a browser reads it: percent escapes decoded and lowercased
        // ("%6cocalhost" is localhost). A DNS name may end in the root's dot
        // ("localhost."); it names the same host.
        let decoded = if host.starts_with('[') { host.to_string() } else { browser_host(&super::percent_decode(host)) };
        let host = if decoded.starts_with('[') { decoded.as_str() } else { decoded.strip_suffix('.').unwrap_or(&decoded) };
        if host.is_empty() || host.ends_with('.') {
            return None;
        }
        let scheme = scheme.to_ascii_lowercase();
        let port = match port.filter(|p| !p.is_empty()) {
            // Digits only: Rust would read "+8080" as a port, a browser wouldn't.
            Some(p) if p.bytes().all(|b| b.is_ascii_digit()) => p.parse().ok().filter(|&p| p != 0)?,
            Some(_) => return None,
            None => match scheme.as_str() {
                "http" | "ws" => 80,
                "https" | "wss" => 443,
                _ => return None,
            },
        };
        Some(Link { scheme, host: host.to_ascii_lowercase(), port, authority: host_start..end })
    }

    /// A web link to this computer's own loopback (or every address, which
    /// a server listening on 0.0.0.0 prints): only reachable from where it
    /// was printed.
    pub(super) fn is_local_web(&self) -> bool {
        if !matches!(self.scheme.as_str(), "http" | "https") {
            return false;
        }
        let host = self.host.as_str();
        if host == "localhost" || host.ends_with(".localhost") {
            return true;
        }
        if let Some(v4) = ipv4_of(host) {
            return v4.is_loopback() || v4.is_unspecified();
        }
        if let Some(v6) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
            // An IPv4-mapped address ([::ffff:127.0.0.1]) is the IPv4 one.
            return v6.parse::<Ipv6Addr>().is_ok_and(|a| match a.to_ipv4_mapped() {
                Some(v4) => v4.is_loopback() || v4.is_unspecified(),
                None => a.is_loopback() || a.is_unspecified(),
            });
        }
        false
    }

    /// The forward's target, as `host:port`. A server that listens on every
    /// address is reached as localhost, so the 0.0.0.0 and localhost links
    /// a dev server prints share one forward.
    fn target(&self) -> String {
        // An IPv4 address in any form a browser reads (127.1, 0x7f.0.0.1)
        // as the dotted one, which the remote resolves the same way.
        let dotted = ipv4_of(&self.host)
            .or_else(|| {
                self.host.strip_prefix('[')?.strip_suffix(']')?.parse::<Ipv6Addr>().ok()?.to_ipv4_mapped()
            })
            .map(|a| a.to_string());
        let host = match dotted.as_deref().unwrap_or(self.host.as_str()) {
            "0.0.0.0" => "localhost",
            h if h.strip_prefix('[').and_then(|h| h.strip_suffix(']')).and_then(|a| a.parse::<Ipv6Addr>().ok())
                == Some(Ipv6Addr::UNSPECIFIED) =>
            {
                "localhost"
            }
            h => h,
        };
        format!("{host}:{}", self.port)
    }

    /// Where to open the forward: the listener's port, under the link's own
    /// loopback name when the listener answers on it too (localhost, a
    /// *.localhost name, or 127.x as 127.0.0.1), so an HTTPS certificate
    /// made for that name still matches. Else the listener's address.
    pub(super) fn local_authority(&self, listening: &str) -> String {
        let Some((lhost, lport)) = listening.rsplit_once(':') else { return listening.to_string() };
        let listener_loopback = lhost == "localhost" || lhost.parse::<Ipv4Addr>().is_ok_and(|a| a.is_loopback());
        if !listener_loopback {
            return listening.to_string();
        }
        if self.host == "localhost" || self.host.ends_with(".localhost") {
            return format!("{}:{lport}", self.host);
        }
        // Only 127.0.0.1, where a loopback listener answers; another 127.x
        // address isn't one it listens on.
        match ipv4_of(&self.host) {
            Some(v4) if v4 == Ipv4Addr::LOCALHOST && (lhost == "localhost" || lhost == "127.0.0.1") => format!("{v4}:{lport}"),
            _ => listening.to_string(),
        }
    }

    /// `url` with its host and port swapped for `authority`.
    fn rewrite(&self, url: &str, authority: &str) -> String {
        format!("{}{authority}{}", &url[..self.authority.start], &url[self.authority.end..])
    }
}

/// Where a forward stands.
#[derive(Clone, Debug)]
enum Phase {
    Starting,
    /// Listening at this `host:port` on this computer.
    Listening(String),
    Failed(String),
}

struct Entry {
    id: u64,
    phase: watch::Receiver<Phase>,
    /// Dropping it stops the forward.
    _stop: oneshot::Sender<()>,
}

#[derive(Default)]
struct Inner {
    by_target: HashMap<String, Entry>,
    next: u64,
    /// The host went or the app is quitting: start nothing more.
    closed: bool,
    /// Runs this instead of `rex`, for tests.
    #[cfg(test)]
    program: Option<std::path::PathBuf>,
}

/// One host's forwards, shared by its task (which opens them) and the hub
/// (which closes them with the host).
#[derive(Clone, Default)]
pub(super) struct Forwards(Arc<Mutex<Inner>>);

/// A link ready to open: `url` goes through the forward, which `new` says
/// was just started.
pub(super) struct Opened {
    pub url: String,
    pub new: bool,
}

impl Forwards {
    pub(super) fn list(&self) -> Vec<(String, String, String)> {
        let inner = self.0.lock().unwrap();
        inner.by_target.iter().map(|(target, entry)| {
            let local = match &*entry.phase.borrow() {
                Phase::Listening(local) => local.clone(),
                _ => "Starting…".to_owned(),
            };
            (entry.id.to_string(), target.clone(), local)
        }).collect()
    }

    /// Drop only the listeners selected in the palette. A new forward to the
    /// same host and port may already have replaced one that disappeared.
    pub(super) fn stop(&self, id: &str) {
        self.0.lock().unwrap().by_target.retain(|_, e| e.id.to_string() != id);
    }

    pub(super) fn clear(&self) {
        self.0.lock().unwrap().by_target.clear();
    }

    /// Stop every forward and refuse new ones.
    pub(super) fn close(&self) {
        let mut inner = self.0.lock().unwrap();
        inner.closed = true;
        inner.by_target.clear();
    }

    /// Forward `link` (from `url`) through the server at `server`, keeping the
    /// forward's block in `session`, and give back the URL to open.
    pub(super) async fn open(&self, server: &str, session: Option<&str>, url: &str, link: &Link) -> Result<Opened, String> {
        let (authority, new, _) = self.start(server, session, &link.target(), None).await?;
        Ok(Opened { url: link.rewrite(url, &link.local_authority(&authority)), new })
    }

    /// The external URL must stay unchanged. Bind the requested loopback port
    /// before launching the browser, even if rex chooses a different local port.
    pub(super) async fn callback(&self, server: &str, session: Option<&str>, host: &str, port: u16) -> Result<(String, String), String> {
        let (bind, target) = callback_target(host, port)?;
        let listener = TcpListener::bind((bind, port)).await
            .map_err(|_| format!("Can't listen on {bind}:{port} for sign-in."))?;
        let (address, _, id) = self.start(server, session, &target, Some(listener)).await?;
        Ok((address, id.to_string()))
    }

    async fn start(&self, server: &str, session: Option<&str>, destination: &str, callback: Option<TcpListener>) -> Result<(String, bool, u64), String> {
        let target = if callback.is_some() { format!("Sign-in {destination}") } else { destination.to_string() };
        let (mut phase, new, id) = {
            let mut inner = self.0.lock().unwrap();
            if inner.closed {
                return Err("the host was removed".into());
            }
            match inner.by_target.get(&target) {
                Some(entry) => (entry.phase.clone(), false, entry.id),
                None => {
                    let id = inner.next;
                    inner.next += 1;
                    // Only host:port goes to rex: the URL's path, query and
                    // any userinfo can hold secrets, and a child's arguments
                    // are readable by anyone on this computer for as long as
                    // the forward runs. The full URL stays here.
                    let program = rex_client::local_rex_program();
                    #[cfg(test)]
                    let program = inner.program.clone().unwrap_or(program);
                    let child = spawn(&program, server, session, destination)?;
                    let (tx, rx) = watch::channel(Phase::Starting);
                    let (stop, stopped) = oneshot::channel();
                    inner.by_target.insert(target.clone(), Entry { id, phase: rx.clone(), _stop: stop });
                    tokio::spawn(supervise(child, tx, stopped, Arc::downgrade(&self.0), target.clone(), id, callback));
                    (rx, true, id)
                }
            }
        };
        let phase = phase.wait_for(|p| !matches!(p, Phase::Starting)).await.map(|p| p.clone());
        match phase {
            Ok(Phase::Listening(authority)) if self.0.lock().unwrap().by_target.get(&target).is_some_and(|e| e.id == id) => {
                Ok((authority, new, id))
            }
            Ok(Phase::Failed(error)) => Err(error),
            // Closed while it started.
            _ => Err("the forward closed".into()),
        }
    }
}

fn spawn(program: &std::path::Path, server: &str, session: Option<&str>, target: &str) -> Result<Child, String> {
    let mut cmd = Command::new(program);
    // Flags as one word each, so no value can read as another flag.
    cmd.arg(format!("--server={server}"))
        .arg("--autostart=false")
        .arg("--color=never")
        .args(["forward", "open", "--url-only"]);
    if let Some(s) = session {
        cmd.arg(format!("--session={s}"));
    }
    cmd.arg(target).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // If the app dies without stopping it, the forward goes too.
    // SAFETY: prctl is async-signal-safe and touches nothing but this process.
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    cmd.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "forwarding needs the rex command, and it isn't installed".to_string(),
        _ => format!("couldn't run rex: {e}"),
    })
}

/// Wait for the forward to listen, then keep it until it ends or is stopped.
async fn supervise(
    mut child: Child,
    phase: watch::Sender<Phase>,
    mut stop: oneshot::Receiver<()>,
    inner: std::sync::Weak<Mutex<Inner>>,
    target: String,
    id: u64,
    callback: Option<TcpListener>,
) {
    let forget = || {
        if let Some(inner) = inner.upgrade() {
            let mut inner = inner.lock().unwrap();
            if inner.by_target.get(&target).is_some_and(|e| e.id == id) {
                inner.by_target.remove(&target);
            }
        }
    };
    let mut stdout = BufReader::new(child.stdout.take().expect("piped"));
    let mut stderr = child.stderr.take().expect("piped");
    // It prints the URL to open, with the forward's host and port, once it
    // listens.
    let mut line = String::new();
    let first = tokio::select! {
        r = tokio::time::timeout(START_TIMEOUT, stdout.read_line(&mut line)) => r,
        _ = &mut stop => {
            terminate(&mut child).await;
            return;
        }
    };
    let listening = match first {
        Ok(Ok(n)) if n > 0 => Link::parse(line.trim()).map(|l| line.trim()[l.authority].to_string()),
        _ => None,
    };
    let Some(authority) = listening else {
        let timed_out = first.is_err();
        terminate(&mut child).await;
        let mut err = String::new();
        let _ = tokio::time::timeout(Duration::from_secs(1), stderr.read_to_string(&mut err)).await;
        let err = err.trim().trim_start_matches("Error: ").trim();
        let message = if !err.is_empty() {
            err.to_string()
        } else if timed_out {
            "rex forward open didn't start in time".to_string()
        } else {
            "rex forward open stopped without forwarding".to_string()
        };
        forget();
        let _ = phase.send(Phase::Failed(message));
        return;
    };
    let local = callback.as_ref().and_then(|l| l.local_addr().ok()).map(|a| a.to_string());
    let _ = phase.send(Phase::Listening(local.unwrap_or_else(|| authority.clone())));
    // Keep its pipes drained so it never blocks writing.
    tokio::spawn(async move {
        let _ = tokio::io::copy(&mut stdout, &mut tokio::io::sink()).await;
    });
    tokio::spawn(async move {
        let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
    });
    tokio::select! {
        _ = child.wait() => {}
        _ = &mut stop => terminate(&mut child).await,
        _ = async {
            if let Some(listener) = callback {
                let _ = tokio::time::timeout(Duration::from_secs(300), relay_callback(listener, &authority)).await;
            } else {
                std::future::pending::<()>().await;
            }
        } => terminate(&mut child).await,
    }
    forget();
}

fn callback_target(host: &str, port: u16) -> Result<(&'static str, String), String> {
    if port != 0 {
        match host {
            "localhost" | "127.0.0.1" => return Ok(("127.0.0.1", format!("{host}:{port}"))),
            "::1" | "[::1]" => return Ok(("::1", format!("[::1]:{port}"))),
            _ => {}
        }
    }
    Err("A sign-in callback requires a loopback address and port.".into())
}

/// Ignore speculative browser connects that close without a request. No URL
/// parameters or HTTP content are inspected or recorded.
async fn relay_callback(listener: TcpListener, authority: &str) -> std::io::Result<()> {
    loop {
        let (mut incoming, _) = listener.accept().await?;
        if !matches!(tokio::time::timeout(Duration::from_secs(3), incoming.peek(&mut [0])).await, Ok(Ok(1))) {
            continue;
        }
        let mut outbound = TcpStream::connect(authority).await?;
        tokio::io::copy_bidirectional(&mut incoming, &mut outbound).await?;
        return Ok(());
    }
}

/// SIGTERM first, so rex closes the forward's block on the server; then
/// SIGKILL if it hangs.
async fn terminate(child: &mut Child) {
    // The child isn't reaped until `wait` returns, so its pid is still its own.
    if let Some(pid) = child.id() {
        // SAFETY: kill(2) on our own unreaped child.
        unsafe {
            libc::kill(pid as libc::pid_t, libc::SIGTERM);
        }
    }
    if tokio::time::timeout(Duration::from_secs(2), child.wait()).await.is_err() {
        let _ = child.kill().await;
    }
}

/// Prepare a URL for the desktop on the connection that sent the request.
/// A remote file is copied only after the user has approved that one file.
pub(super) async fn prepare(
    forwards: Forwards, server: String, local: bool, request: serde_json::Value,
) -> Result<serde_json::Value, String> {
    use serde_json::json;
    let url = request["url"].as_str().ok_or("Missing URL.")?;
    let scheme = scheme_of(url).ok_or("Expected an absolute URL.")?;
    if url.len() > 16384 || url.chars().any(char::is_control) || url.contains('\\') {
        return Err("Invalid URL.".into());
    }
    let session = request["session"].as_str().filter(|s| !s.is_empty());
    if scheme == "file" {
        if request["confirmed"] != true { return Err("Opening a file requires approval.".into()); }
        let path = file_path(url)?;
        let path = if local { path } else { download(&server, &path).await? };
        return Ok(json!({"file":path}));
    }
    if matches!(scheme.as_str(), "http" | "https") {
        let link = Link::parse(url).ok_or("Invalid web address.")?;
        if !local && link.is_local_web() {
            let opened = forwards.open(&server, session, url, &link).await?;
            return Ok(json!({"url":opened.url, "forwarded":opened.new}));
        }
        let callback = &request["forward"];
        if !local && !callback.is_null() {
            let host = callback["host"].as_str().ok_or("Missing callback address.")?;
            let port = callback["port"].as_u64().and_then(|p| u16::try_from(p).ok()).ok_or("Invalid callback port.")?;
            let (listener, id) = forwards.callback(&server, session, host, port).await?;
            return Ok(json!({"url":url, "callback":listener, "callback_id":id}));
        }
    }
    Ok(json!({"url":url}))
}

fn file_path(url: &str) -> Result<String, String> {
    let rest = url.split_once("://").ok_or("Missing file path.")?.1;
    let (host, path) = rest.split_once('/').ok_or("Expected an absolute file path.")?;
    let path = super::percent_decode(path);
    if !(host.is_empty() || host.eq_ignore_ascii_case("localhost")) || path.is_empty()
        || path.chars().any(char::is_control) || rest.contains(['?', '#']) || path.contains(['*','?','[','\\'])
        || path.split('/').any(|s| matches!(s, "." | ".." | ""))
    {
        return Err("Expected a single absolute file path.".into());
    }
    Ok(format!("/{path}"))
}

async fn download(server: &str, path: &str) -> Result<String, String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    use std::fs;
    let name = path.rsplit('/').next().ok_or("Missing file name.")?;
    let dir = std::env::temp_dir().join(format!("little-arms-{}", std::fs::read_to_string("/proc/sys/kernel/random/uuid")
        .map_err(|_| "Can't allocate a temporary download.")?.trim()));
    fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|_| "Can't create a private download folder.")?;
    let dest = dir.join(name);
    let copy = Command::new(rex_client::local_rex_program()).arg(format!("--server={server}")).args(["--autostart=false", "cp", "--"])
        .arg(format!(":{path}")).arg(&dest).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .kill_on_drop(true).status();
    if !matches!(tokio::time::timeout(Duration::from_secs(120), copy).await, Ok(Ok(s)) if s.success())
        || !fs::symlink_metadata(&dest).is_ok_and(|m| m.is_file())
        || fs::set_permissions(&dest, fs::Permissions::from_mode(0o600)).is_err()
    {
        let _ = fs::remove_dir_all(dir);
        return Err("Couldn't copy that file from the remote server.".into());
    }
    Ok(dest.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ipv4_as_a_browser_does() {
        for (host, want) in [("127.1", "127.0.0.1"), ("127.0.0.1", "127.0.0.1"), ("0x7f.1", "127.0.0.1"),
                             ("2130706433", "127.0.0.1"), ("0177.0.0.1", "127.0.0.1"), ("0", "0.0.0.0"),
                             ("10.1.2", "10.1.0.2")] {
            assert_eq!(ipv4_of(host).map(|a| a.to_string()).as_deref(), Some(want), "{host}");
        }
        for host in ["localhost", "1.2.3.4.5", "256.1.1.1", "1..2", "example.com", ""] {
            assert_eq!(ipv4_of(host), None, "{host}");
        }
        let link = Link::parse("http://%6cocalHost:3000/a?b=1").unwrap();
        assert!(link.is_local_web());
        assert_eq!(link.target(), "localhost:3000");
        assert_eq!(link.rewrite("http://%6cocalHost:3000/a?b=1", "localhost:9"), "http://localhost:9/a?b=1");
        let link = Link::parse("http://[::ffff:127.0.0.1]:3000/x").unwrap();
        assert!(link.is_local_web());
        assert_eq!(link.target(), "127.0.0.1:3000");
        for url in ["http://\u{ff4c}ocalhost:3000/w", "http://localhost\u{3002}:3000/d"] {
            let link = Link::parse(url).unwrap();
            assert!(link.is_local_web(), "{url}");
            assert_eq!(link.target(), "localhost:3000");
        }
        let tls = Link::parse("https://127.0.0.1:3000/review").unwrap();
        assert_eq!(tls.local_authority("localhost:41000"), "127.0.0.1:41000");
        assert_eq!(Link::parse("http://app.localhost:3000/").unwrap().local_authority("127.0.0.1:41000"), "app.localhost:41000");
        assert_eq!(Link::parse("http://[::1]:3000/").unwrap().local_authority("localhost:41000"), "localhost:41000");
        assert_eq!(Link::parse("http://127.0.0.2:3000/").unwrap().local_authority("127.0.0.1:41000"), "127.0.0.1:41000");
        let link = Link::parse("http://127.1:3000/x").unwrap();
        assert!(link.is_local_web());
        assert_eq!(link.target(), "127.0.0.1:3000");
    }

    #[tokio::test]
    async fn sign_in_is_loopback_only_and_finishes_after_one_request() {
        use tokio::io::AsyncWriteExt;
        for host in ["example.org", "0.0.0.0", "localhost:80", "::", "127.0.0.1/path"] {
            assert!(callback_target(host, 80).is_err());
        }
        assert!(callback_target("localhost", 0).is_err());
        let remote = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = local.local_addr().unwrap();
        let dest = remote.local_addr().unwrap().to_string();
        let relay = tokio::spawn(async move { relay_callback(local, &dest).await });
        drop(TcpStream::connect(addr).await.unwrap());
        let mut browser = TcpStream::connect(addr).await.unwrap();
        browser.write_all(b"abc").await.unwrap();
        browser.shutdown().await.unwrap();
        let (mut service, _) = remote.accept().await.unwrap();
        let mut request = String::new();
        service.read_to_string(&mut request).await.unwrap();
        assert_eq!(request, "abc");
        service.write_all(b"ok").await.unwrap();
        service.shutdown().await.unwrap();
        let mut response = String::new();
        browser.read_to_string(&mut response).await.unwrap();
        assert_eq!(response, "ok");
        relay.await.unwrap().unwrap();
        assert!(TcpStream::connect(addr).await.is_err());
    }

    #[test]
    fn file_links_name_one_absolute_file() {
        assert_eq!(file_path("file:///tmp/a%20b.pdf").unwrap(), "/tmp/a b.pdf");
        assert_eq!(file_path("file://localhost/etc/hosts").unwrap(), "/etc/hosts");
        for url in ["file://elsewhere/tmp/f", "file:///tmp/../foo", "file:///tmp/%2e%2e/foo",
                    "file:///tmp/%2a", "file:///tmp/%00", "file:///tmp/list?glob", "file:relative", "file:///tmp/"] {
            assert!(file_path(url).is_err(), "{url}");
        }
    }

    #[test]
    fn parses_links() {
        let l = Link::parse("http://localhost:5173/app?x=1#y").unwrap();
        assert_eq!((l.host.as_str(), l.port, l.target()), ("localhost", 5173, "localhost:5173".into()));
        assert_eq!(l.rewrite("http://localhost:5173/app?x=1#y", "localhost:40001"), "http://localhost:40001/app?x=1#y");
        let l = Link::parse("https://me:p@ss@127.0.0.1").unwrap();
        assert_eq!((l.port, l.target()), (443, "127.0.0.1:443".into()));
        assert_eq!(l.rewrite("https://me:p@ss@127.0.0.1", "localhost:9"), "https://me:p@ss@localhost:9");
        let l = Link::parse("http://[::1]:8080").unwrap();
        assert_eq!((l.host.as_str(), l.port), ("[::1]", 8080));
        assert_eq!(Link::parse("http://0.0.0.0:3000/").unwrap().target(), "localhost:3000");
        assert_eq!(Link::parse("http://[::]:3000/").unwrap().target(), "localhost:3000");
        assert_eq!(Link::parse("HTTP://LocalHost:1").unwrap().host, "localhost");
        let dotted = Link::parse("http://localhost.:5173/x").unwrap();
        assert_eq!((dotted.target(), dotted.is_local_web()), ("localhost:5173".into(), true));
        assert_eq!(dotted.rewrite("http://localhost.:5173/x", "localhost:9"), "http://localhost:9/x");
        assert!(Link::parse("http://127.0.0.1.:80").unwrap().is_local_web());
        for bad in ["localhost:3000", "http://", "http://:80", "http://x:99999", "http://x:0", "http://[::1]x", "gopher://x", "http://.:80", "http://localhost..:80", "http://localhost:+8080/"] {
            assert!(Link::parse(bad).is_none(), "{bad}");
        }
    }

    /// A stand-in for rex: it records its arguments and pid, then acts like
    /// `forward open --url-only` would, or fails when the target says so.
    fn fake_rex(dir: &std::path::Path) -> std::path::PathBuf {
        let script = dir.join("rex");
        std::fs::write(
            &script,
            format!(
                r#"#!/bin/sh
for last; do :; done
echo $$ >> {d}/pids
printf '%s\n' "$@" > {d}/args
case "$last" in
  *:9) echo "Error: no such port" >&2; exit 3 ;;
esac
# rex takes host:port as http, and prints it with where it listens.
echo "http://localhost:40001"
trap 'echo term >> {d}/terms; exit 0' TERM
while :; do sleep 0.05; done
"#,
                d = dir.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        script
    }

    #[test]
    fn forwards_once_per_target_and_closes() {
        let dir = std::env::temp_dir().join(format!("la-forward-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let program = fake_rex(&dir);
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let forwards = Forwards::default();
            forwards.0.lock().unwrap().program = Some(program);
            let url = "http://0.0.0.0:5173/app?x=1";
            let link = Link::parse(url).unwrap();
            let first = forwards.open("ssh://box", Some("s1"), url, &link).await.unwrap();
            assert_eq!((first.url.as_str(), first.new), ("http://localhost:40001/app?x=1", true));
            let args = std::fs::read_to_string(dir.join("args")).unwrap();
            assert_eq!(
                args.lines().collect::<Vec<_>>(),
                ["--server=ssh://box", "--autostart=false", "--color=never", "forward", "open", "--url-only",
                 "--session=s1", "localhost:5173"]
            );
            // The same target again reuses the forward, with the new path,
            // however the link names the server's own address.
            let url2 = "http://localhost:5173/other";
            let again = forwards.open("ssh://box", None, url2, &Link::parse(url2).unwrap()).await.unwrap();
            assert_eq!((again.url.as_str(), again.new), ("http://localhost:40001/other", false));
            assert_eq!(std::fs::read_to_string(dir.join("pids")).unwrap().lines().count(), 1);
            // A failure comes back with rex's own message, and isn't kept.
            let bad = "http://localhost:9/";
            let err = forwards.open("ssh://box", None, bad, &Link::parse(bad).unwrap()).await.err().unwrap();
            assert_eq!(err, "no such port");
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert!(!forwards.0.lock().unwrap().by_target.contains_key("localhost:9"));
            // Stop one listener, then reuse the target. A stale palette
            // entry must never close its replacement or another listener.
            let other = "http://localhost:5174/";
            forwards.open("ssh://box", None, other, &Link::parse(other).unwrap()).await.unwrap();
            let (id, _, _) = forwards.list().into_iter().find(|(_, t, _)| t == "localhost:5174").unwrap();
            forwards.stop(&id);
            assert_eq!(forwards.list().len(), 1);
            assert!(forwards.open("ssh://box", None, other, &Link::parse(other).unwrap()).await.unwrap().new);
            forwards.stop(&id);
            assert_eq!(forwards.list().len(), 2);
            // Closing stops the running forward with SIGTERM and refuses more.
            forwards.close();
            for _ in 0..100 {
                if std::fs::read_to_string(dir.join("terms")).is_ok_and(|s| s.lines().count() == 3) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert_eq!(std::fs::read_to_string(dir.join("terms")).unwrap().lines().count(), 3);
            assert!(forwards.open("ssh://box", None, url, &link).await.is_err());
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn finds_schemes_only_at_the_start() {
        assert_eq!(scheme_of("HTTPS://x").as_deref(), Some("https"));
        assert_eq!(scheme_of("mailto:me@x").as_deref(), Some("mailto"));
        for bare in ["localhost:54321?next=https://example.com", "localhost.:5173/app", "127.0.0.1:80", "x", "1http://y"] {
            assert_eq!(scheme_of(bare), None, "{bare}");
        }
        let bare = format!("http://{}", "localhost.:5173/app");
        assert!(Link::parse(&bare).unwrap().is_local_web());
    }

    #[test]
    fn knows_local_web_links() {
        for local in ["http://localhost:1", "https://app.localhost", "http://127.0.0.2:8", "http://0.0.0.0:1", "http://[::1]:1", "http://[::]:2"] {
            assert!(Link::parse(local).unwrap().is_local_web(), "{local}");
        }
        for remote in ["http://example.com", "http://10.0.0.1:80", "ws://localhost:1", "http://[2001:db8::1]:1", "http://localhost.example.com"] {
            assert!(!Link::parse(remote).unwrap().is_local_web(), "{remote}");
        }
    }
}
