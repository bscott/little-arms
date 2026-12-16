//! Ways to reach a Rex server, and opening a WebSocket over each of them.
//!
//! Endpoints take the forms `rex -S` accepts: a Unix socket path, an
//! `ssh://[USER@]HOST[:PORT][/SOCKET]` address, an `http(s)://` URL, or a
//! bare host with or without a port.

use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Mutex, OnceLock};
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpStream, UnixStream};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{HeaderValue, Request};
use tokio_tungstenite::WebSocketStream;

use crate::{Error, Result};

/// For a single control handshake. OpenSSH invokes the client executable
/// as its askpass helper. Only the UI that started the attempt gets its
/// process ID (to check the helper's parent) and approval messages.
pub struct SshAuth {
    pub socket: PathBuf,
    pub started: tokio::sync::oneshot::Sender<(u32, tokio::process::ChildStderr)>,
}

#[derive(Debug, Clone, Default)]
struct SshAgentConfig {
    /// "system", "custom", or "none".
    mode: String,
    custom_path: String,
}

fn ssh_agent_config() -> &'static Mutex<SshAgentConfig> {
    static CFG: OnceLock<Mutex<SshAgentConfig>> = OnceLock::new();
    CFG.get_or_init(|| Mutex::new(SshAgentConfig { mode: "system".into(), custom_path: String::new() }))
}

/// Configure which SSH agent `ssh://` connections use (Settings > Remote Hosts > SSH).
pub fn set_ssh_agent(mode: &str, custom_path: &str) {
    let mut cfg = ssh_agent_config().lock().unwrap();
    cfg.mode = mode.trim().to_ascii_lowercase();
    cfg.custom_path = custom_path.trim().to_string();
}

/// Probe the selected SSH agent with `ssh-add -l` and return a short status line.
/// Runs with a hard timeout so a stalled or wrong socket can never hang.
pub fn probe_ssh_agent(mode: &str, custom_path: &str) -> String {
    use std::io::Read;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let m = mode.trim().to_ascii_lowercase();
    if m == "none" {
        return "SSH agent disabled. ssh still uses the key files in your ssh configuration.".into();
    }
    let custom = custom_path.trim();
    if m == "custom" && custom.is_empty() {
        return "Enter a custom SSH agent socket path.".into();
    }
    let mut cmd = std::process::Command::new("ssh-add");
    cmd.arg("-l").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if m == "custom" {
        cmd.env("SSH_AUTH_SOCK", custom);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(_) => return "ssh-add is not installed. ssh still uses the key files in your ssh configuration.".into(),
    };
    let deadline = Instant::now() + Duration::from_millis(1500);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return if m == "custom" {
                        format!("Timed out reaching the SSH agent at {custom}.")
                    } else {
                        "Timed out reaching the system SSH agent.".into()
                    };
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return "Could not check the SSH agent.".into();
            }
        }
    };
    let mut stdout_buf = String::new();
    let mut stderr_buf = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_string(&mut stdout_buf);
    }
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_string(&mut stderr_buf);
    }
    if status.success() {
        let count = stdout_buf.lines().filter(|l| !l.trim().is_empty()).count();
        if count == 1 {
            "1 key loaded in the SSH agent.".into()
        } else {
            format!("{count} keys loaded in the SSH agent.")
        }
    } else {
        let stderr = stderr_buf.to_ascii_lowercase();
        let stdout = stdout_buf.to_ascii_lowercase();
        if stderr.contains("no identities") || stdout.contains("no identities") {
            if m == "custom" {
                "The custom agent has no keys loaded. ssh still uses the key files in your ssh configuration.".into()
            } else {
                "The system agent has no keys loaded. ssh still uses the key files in your ssh configuration.".into()
            }
        } else if m == "custom" {
            format!("Could not reach the SSH agent at {custom}.")
        } else {
            "No SSH agent is running. ssh still uses the key files in your ssh configuration.".into()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    /// A Unix socket on this machine.
    Unix(PathBuf),
    /// A server reached through the system `ssh`, which runs
    /// `rex __internal dial-stdio` on the far side.
    Ssh { target: String, port: Option<u16>, socket: Option<String> },
    /// A server listening for WebSockets over TCP, with or without TLS,
    /// such as Rex's Tailscale listener. `base` is `http(s)://host[:port]`.
    Web { base: String },
}

impl Endpoint {
    /// Parse an address into the endpoints to try, in order. A bare host
    /// expands the way `rex -S` does: HTTPS on 443, then HTTPS and HTTP on
    /// Rex's port 7297. A host with a port is always an address.
    pub fn parse(address: &str) -> Result<Vec<Endpoint>> {
        let a = address.trim();
        if a.is_empty() {
            return Err(Error::Protocol("empty address".into()));
        }
        if a.starts_with('/') {
            return Ok(vec![Endpoint::Unix(PathBuf::from(a))]);
        }
        if let Some((scheme, rest)) = a.split_once("://") {
            return match scheme.to_ascii_lowercase().as_str() {
                "unix" => Ok(vec![Endpoint::Unix(parse_unix_uri_path(rest)?)]),
                "ssh" => Ok(vec![parse_ssh(rest)?]),
                s @ ("https" | "http") => {
                    if rest.contains(['?', '#']) {
                        return Err(Error::Protocol(format!("endpoint {a} must not include a query or fragment")));
                    }
                    let (authority, raw_path) = match rest.find('/') {
                        Some(i) => (&rest[..i], &rest[i..]),
                        None => (rest, ""),
                    };
                    if authority.is_empty() {
                        return Err(Error::Protocol(format!("no host in {a}")));
                    }
                    let (account, bare) = split_web_authority(authority)?;
                    // Validate bracketed IPv6 zone escaping if present.
                    let _ = parse_web_connect_target(bare, s == "https")?;
                    let prefix = normalize_web_path(raw_path)?;
                    let tls = s == "https";
                    let auth = match account {
                        Some(acct) => format!("{acct}@{bare}"),
                        None => bare.to_string(),
                    };
                    let base = format!("{}://{auth}{prefix}", if tls { "https" } else { "http" });
                    Ok(vec![Endpoint::Web { base }])
                }
                "ws" | "wss" => Err(Error::Protocol(format!("unsupported scheme {scheme}:// in {a} (use http:// or https://)"))),
                _ => Err(Error::Protocol(format!("unsupported address {a}"))),
            };
        }
        if a.contains(['/', '?', '#']) {
            return Err(Error::Protocol(format!("bare host {a} must not include a path, query, or fragment")));
        }
        let (account, bare) = split_web_authority(a)?;
        let _ = parse_web_connect_target(bare, false)?;
        let auth = match account {
            Some(acct) => format!("{acct}@{bare}"),
            None => bare.to_string(),
        };
        if has_port(bare) {
            return Ok(vec![
                Endpoint::Web { base: format!("https://{auth}") },
                Endpoint::Web { base: format!("http://{auth}") },
            ]);
        }
        Ok(vec![
            Endpoint::Web { base: format!("https://{auth}") },
            Endpoint::Web { base: format!("https://{auth}:7297") },
            Endpoint::Web { base: format!("http://{auth}:7297") },
        ])
    }

    /// A short form for showing to people.
    pub fn display(&self) -> String {
        match self {
            Endpoint::Unix(p) => p.display().to_string(),
            Endpoint::Ssh { .. } | Endpoint::Web { .. } => self.address(),
        }
    }

    /// The address as `rex -S` takes it, which `parse` reads back.
    pub fn address(&self) -> String {
        match self {
            Endpoint::Unix(p) => format!("unix://{}", encode_unix_uri_path(p)),
            Endpoint::Ssh { target, port, socket } => {
                // An IPv6 host goes in brackets, after any user.
                let (user, host) = match target.rsplit_once('@') {
                    Some((u, h)) => (format!("{u}@"), h),
                    None => (String::new(), target.as_str()),
                };
                let host = if host.contains(':') { format!("[{host}]") } else { host.to_string() };
                let port = port.map(|p| format!(":{p}")).unwrap_or_default();
                format!("ssh://{user}{host}{port}{}", socket.as_deref().unwrap_or_default())
            }
            Endpoint::Web { base } => base.clone(),
        }
    }

    /// Whether this endpoint connects in cleartext over HTTP to a host that
    /// does not look local, private, or on a tailnet.
    pub fn is_cleartext_public(&self) -> bool {
        let Endpoint::Web { base } = self else { return false };
        if !base.starts_with("http://") {
            return false;
        }
        let Some((host, _)) = split_web_host(base) else { return false };
        if host.chars().any(char::is_whitespace) {
            return false;
        }
        let lower = host.to_ascii_lowercase();
        let trimmed = lower.trim_end_matches('.');
        if trimmed.is_empty() {
            return false;
        }
        let ip_candidate = trimmed.split('%').next().unwrap_or(trimmed);
        if let Ok(ip) = ip_candidate.parse::<std::net::IpAddr>() {
            return !match ip {
                std::net::IpAddr::V4(v4) => is_non_public_v4(v4),
                std::net::IpAddr::V6(v6) => is_non_public_v6(v6),
            };
        }
        !(trimmed == "localhost"
            || trimmed.ends_with(".localhost")
            || trimmed.ends_with(".ts.net")
            || trimmed.ends_with(".local"))
    }

    /// Whether any parsed endpoint for `address` would try cleartext HTTP to a
    /// public host.
    pub fn address_looks_open(address: &str) -> bool {
        Endpoint::parse(address).is_ok_and(|eps| eps.iter().any(Endpoint::is_cleartext_public))
    }

    /// A short default display name derived from an address string.
    pub fn guess_name(address: &str) -> String {
        let Ok(eps) = Endpoint::parse(address) else {
            return String::new();
        };
        let Some(first) = eps.first() else {
            return String::new();
        };
        match first {
            Endpoint::Unix(path) => {
                let mut parts: Vec<&str> = path.to_str().unwrap_or_default().split('/').filter(|p| !p.is_empty()).collect();
                let last = parts.pop().unwrap_or_default();
                let file = last.strip_suffix(".sock").unwrap_or(last);
                if (file == "server" || file == "rex")
                    && let Some(parent) = parts.pop()
                {
                    parent.to_string()
                } else if !file.is_empty() {
                    file.to_string()
                } else {
                    "socket".to_string()
                }
            }
            Endpoint::Ssh { target, .. } => {
                let host = target.rsplit_once('@').map_or(target.as_str(), |(_, h)| h);
                shorten_host_name(host, host.contains(':'))
            }
            Endpoint::Web { base } => {
                if let Some((host, bracketed)) = split_web_host(base) {
                    shorten_host_name(host, bracketed)
                } else {
                    String::new()
                }
            }
        }
    }

    /// Open a WebSocket to `path` (such as `/api/control`) asking for
    /// `subprotocol`.
    pub(crate) async fn websocket(&self, path: &str, subprotocol: &'static str) -> Result<WebSocketStream<BoxIo>> {
        self.websocket_with_auth(path, subprotocol, None).await
    }

    pub(crate) async fn websocket_with_auth(
        &self, path: &str, subprotocol: &'static str, auth: Option<SshAuth>,
    ) -> Result<WebSocketStream<BoxIo>> {
        let (io, url, account): (BoxIo, String, Option<String>) = match self {
            Endpoint::Unix(socket) => (Box::new(UnixStream::connect(socket).await?), format!("ws://localhost{path}"), None),
            Endpoint::Ssh { .. } => (Box::new(self.ssh_stdio(auth).await?), format!("ws://localhost{path}"), None),
            Endpoint::Web { base } => {
                let (tls, rest) = match base.strip_prefix("https://") {
                    Some(h) => (true, h),
                    None => (false, base.trim_start_matches("http://")),
                };
                let (authority, raw_path) = match rest.find('/') {
                    Some(i) => (&rest[..i], &rest[i..]),
                    None => (rest, ""),
                };
                let prefix = normalize_web_path(raw_path)?;
                // An ACCOUNT@ prefix selects a login-server account via the
                // `rex.as.<account>` WebSocket subprotocol, matching `rex -S`.
                let (account, bare) = split_web_authority(authority)?;
                let target = parse_web_connect_target(bare, tls)?;
                let tcp = tokio::time::timeout(std::time::Duration::from_secs(8), connect_web_target(&target))
                    .await
                    .map_err(|_| Error::Protocol(format!("timed out reaching {}", target.http_hostport)))??;
                let url = format!("{}://{}{prefix}{path}", if tls { "wss" } else { "ws" }, target.http_hostport);
                if tls {
                    let connector = tls_connector()?;
                    let server_name = rustls::pki_types::ServerName::try_from(target.tls_host.clone())
                        .map_err(|_| Error::Protocol(format!("tls: invalid server name {}", target.tls_host)))?;
                    let stream = connector.connect(server_name, tcp).await.map_err(|e| Error::Protocol(format!("tls: {e}")))?;
                    (Box::new(stream), url, account)
                } else {
                    (Box::new(tcp), url, account)
                }
            }
        };
        let request = request(&url, subprotocol, account.as_deref())?;
        let (ws, _) = tokio_tungstenite::client_async(request, io).await?;
        Ok(ws)
    }

    async fn ssh_stdio(&self, auth: Option<SshAuth>) -> Result<ChildIo> {
        let Endpoint::Ssh { target, port, socket } = self else { unreachable!() };
        // Parsing already checked these; check again so a hand-built
        // endpoint can't slip an option or a shell command past ssh.
        check_ssh_target(target)?;
        if let Some(s) = socket {
            check_ssh_socket(s)?;
        }
        let ssh = std::env::var("LITTLE_ARMS_SSH").unwrap_or_else(|_| "ssh".into());
        let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
        let control_dir = PathBuf::from(runtime).join("little-arms");
        let _ = std::fs::create_dir_all(&control_dir);
        let mut cmd = Command::new(ssh);
        let agent = ssh_agent_config().lock().unwrap().clone();
        match agent.mode.as_str() {
            "none" => {
                cmd.env_remove("SSH_AUTH_SOCK");
                cmd.args(["-o", "IdentityAgent=none"]);
            }
            "custom" if !agent.custom_path.is_empty() => {
                cmd.env("SSH_AUTH_SOCK", &agent.custom_path);
                // Use OpenSSH's SSH_AUTH_SOCK keyword so an IdentityAgent in
                // ~/.ssh/config is overridden without running %-token or
                // ${VAR} expansion on the path.
                cmd.args(["-o", "IdentityAgent=SSH_AUTH_SOCK"]);
            }
            _ => {}
        }
        if let Some(auth) = &auth {
            cmd.env("SSH_ASKPASS", std::env::current_exe()?)
                .env("SSH_ASKPASS_REQUIRE", "force")
                .env("LITTLE_ARMS_ASKPASS_SOCKET", &auth.socket)
                .args(["-o", "NumberOfPasswordPrompts=1", "-o", "ConnectTimeout=15"]);
        } else {
            // Data channels must never initiate their own prompts.
            cmd.args(["-o", "BatchMode=yes"]);
        }
        cmd.arg("-T")
            .args(["-o", "ServerAliveInterval=15"])
            .args(["-o", "ControlMaster=auto"])
            .args(["-o", "ControlPersist=60"])
            .args(["-o", &format!("ControlPath={}/ssh-%C", control_dir.display())]);
        if let Some(p) = port {
            if *p == 0 {
                return Err(Error::Protocol("bad port 0".into()));
            }
            cmd.args(["-p", &p.to_string()]);
        }
        // `--` ends ssh's options, so the destination is never read as one.
        cmd.arg("--")
            .arg(target)
            .arg(remote_command(socket.as_deref()))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            // Approval URLs can be private. Only the initiating UI sees them.
            .stderr(if auth.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() })
            .kill_on_drop(true);
        let mut child = cmd.spawn().map_err(|e| Error::Protocol(format!("couldn't run ssh: {e}")))?;
        let stdin = child.stdin.take().ok_or_else(|| Error::Protocol("ssh stdin".into()))?;
        let stdout = child.stdout.take().ok_or_else(|| Error::Protocol("ssh stdout".into()))?;
        if let Some(auth) = auth {
            let pid = child.id().ok_or(Error::Closed)?;
            let stderr = child.stderr.take().ok_or_else(|| Error::Protocol("ssh stderr".into()))?;
            auth.started.send((pid, stderr)).map_err(|_| Error::Closed)?;
        }
        Ok(ChildIo { child, stdin, stdout })
    }
}

/// The command ssh runs on the far side. ssh joins its arguments into one
/// string for the remote login shell, so this is that string. The script
/// finds rex the way the CLI does (PATH, then ~/.local/bin) and takes its
/// arguments as `"$@"`, so the socket path reaches rex as one literal word
/// after a single layer of quoting.
fn remote_command(socket: Option<&str>) -> String {
    const SCRIPT: &str = "if command -v rex >/dev/null 2>&1; then exec rex __internal dial-stdio \"$@\"; \
                          else exec \"$HOME/.local/bin/rex\" __internal dial-stdio \"$@\"; fi";
    let mut cmd = format!("sh -c {} rex-dial", shell_quote(SCRIPT));
    if let Some(s) = socket {
        cmd.push_str(" -S ");
        cmd.push_str(&shell_quote(s));
    }
    cmd
}

/// Any byte stream a WebSocket can run over.
pub(crate) trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}
pub(crate) type BoxIo = Box<dyn Io>;

fn tls_connector() -> Result<tokio_rustls::TlsConnector> {
    static CONFIG: OnceLock<std::sync::Arc<rustls::ClientConfig>> = OnceLock::new();
    if let Some(cfg) = CONFIG.get() {
        return Ok(tokio_rustls::TlsConnector::from(cfg.clone()));
    }
    let mut roots = rustls::RootCertStore::empty();
    let native = rustls_native_certs::load_native_certs();
    let (added, _) = roots.add_parsable_certificates(native.certs);
    if added == 0 {
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    }
    let cfg = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|e| Error::Protocol(format!("tls: {e}")))?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let cfg = std::sync::Arc::new(cfg);
    let _ = CONFIG.set(cfg.clone());
    Ok(tokio_rustls::TlsConnector::from(cfg))
}

fn request(url: &str, subprotocol: &'static str, account: Option<&str>) -> Result<Request<()>> {
    let mut request = url.into_client_request()?;
    let proto = match account {
        Some(acct) => HeaderValue::try_from(format!("{subprotocol},rex.as.{acct}"))
            .map_err(|_| Error::Protocol(format!("bad account {acct}")))?,
        None => HeaderValue::from_static(subprotocol),
    };
    request.headers_mut().insert("Sec-WebSocket-Protocol", proto);
    Ok(request)
}

fn percent_decode_bytes(s: &str) -> Result<Vec<u8>> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let Some(&hi) = bytes.get(i + 1) else {
                return Err(Error::Protocol(format!("invalid percent-encoding in {s}")));
            };
            let Some(&lo) = bytes.get(i + 2) else {
                return Err(Error::Protocol(format!("invalid percent-encoding in {s}")));
            };
            let (Some(hi), Some(lo)) = ((hi as char).to_digit(16), (lo as char).to_digit(16)) else {
                return Err(Error::Protocol(format!("invalid percent-encoding in {s}")));
            };
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Ok(out)
}

fn percent_decode(s: &str) -> Result<String> {
    String::from_utf8(percent_decode_bytes(s)?).map_err(|_| Error::Protocol(format!("invalid UTF-8 in {s}")))
}

/// Parse the path after `unix://` the way `rex -S` and `hosts.put` do:
/// require an absolute path with no query/fragment/control chars, and
/// percent-decode `%XX` escapes (e.g. `edge%20socket.sock` -> `edge socket.sock`).
pub(crate) fn parse_unix_uri_path(rest: &str) -> Result<PathBuf> {
    if rest.contains(['?', '#']) {
        return Err(Error::Protocol(format!("unix endpoint {rest} must not include a query or fragment")));
    }
    if rest.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(Error::Protocol(format!("invalid control character in unix path {rest:?}")));
    }
    if !rest.starts_with('/') {
        return Err(Error::Protocol(format!("unix endpoint must be an absolute path: {rest}")));
    }
    let decoded = percent_decode_bytes(rest)?;
    if decoded.contains(&0) {
        return Err(Error::Protocol(format!("invalid NUL byte in unix path {rest:?}")));
    }
    #[cfg(unix)]
    {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;
        Ok(PathBuf::from(OsString::from_vec(decoded)))
    }
    #[cfg(not(unix))]
    {
        let s = String::from_utf8(decoded).map_err(|_| Error::Protocol(format!("invalid UTF-8 in unix path {rest:?}")))?;
        Ok(PathBuf::from(s))
    }
}

fn encode_unix_uri_path(path: &std::path::Path) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes()
    };
    #[cfg(not(unix))]
    let owned = path.to_string_lossy().into_owned();
    #[cfg(not(unix))]
    let bytes = owned.as_bytes();
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        let keep = b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/' | b'$' | b'&' | b'+' | b',' | b':' | b';' | b'=' | b'@');
        if keep {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

/// Normalize a web endpoint path prefix the way Go's `net/url` (`rex -S`) does:
/// reject control chars and bad `%` escapes, trim trailing slashes, and
/// percent-encode spaces, UTF-8, and non-path bytes using uppercase hex.
fn normalize_web_path(raw: &str) -> Result<String> {
    if raw.is_empty() {
        return Ok(String::new());
    }
    if raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(Error::Protocol(format!("invalid control character in path {raw:?}")));
    }
    let mut decoded = percent_decode_bytes(raw)?;
    while decoded.last() == Some(&b'/') {
        decoded.pop();
    }
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(decoded.len());
    for b in decoded {
        let keep = b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/' | b'$' | b'&' | b'+' | b',' | b':' | b';' | b'=' | b'@');
        if keep {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    Ok(out)
}

/// Split an optional `ACCOUNT@` prefix from a web endpoint authority,
/// percent-decoding and validating the account selector the way `rex -S` does.
fn split_web_authority(authority: &str) -> Result<(Option<String>, &str)> {
    let Some((raw_acct, bare)) = authority.rsplit_once('@') else {
        return Ok((None, authority));
    };
    if bare.is_empty() {
        return Err(Error::Protocol(format!("no host in {authority}")));
    }
    if raw_acct.contains(':') {
        return Err(Error::Protocol(format!("endpoint {authority} must not include a password")));
    }
    let acct = percent_decode(raw_acct)?;
    if acct.is_empty()
        || acct.starts_with('-')
        || matches!(acct.as_str(), "." | "..")
        || !acct.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(Error::Protocol(format!("endpoint {authority} account must be a non-empty passwd-style name")));
    }
    Ok((Some(acct), bare))
}

enum WebDialAddr {
    HostPort(String, u16),
    Ipv6 { ip: std::net::Ipv6Addr, port: u16, zone: Option<String> },
}

struct WebConnectTarget {
    /// Address to dial via TCP (resolving named IPv6 zones through `if_nametoindex`).
    dial: WebDialAddr,
    /// Hostname/IP for TLS SNI (no brackets, no zone ID).
    tls_host: String,
    /// `host[:port]` for the WebSocket URL / HTTP `Host` header (RFC 6874: no zone ID).
    http_hostport: String,
}

#[cfg(unix)]
fn resolve_ipv6_zone(zone: &str) -> Result<u32> {
    if let Ok(idx) = zone.parse::<u32>() {
        return Ok(idx);
    }
    unsafe extern "C" {
        fn if_nametoindex(ifname: *const std::ffi::c_char) -> u32;
    }
    let cname = std::ffi::CString::new(zone)
        .map_err(|_| Error::Protocol(format!("invalid network interface {zone:?}")))?;
    // SAFETY: `cname` is a valid NUL-terminated string for the duration of the call.
    let idx = unsafe { if_nametoindex(cname.as_ptr()) };
    if idx == 0 {
        return Err(Error::Protocol(format!("unknown network interface {zone:?}")));
    }
    Ok(idx)
}

async fn connect_web_target(target: &WebConnectTarget) -> Result<TcpStream> {
    match &target.dial {
        WebDialAddr::HostPort(host, port) => Ok(TcpStream::connect((host.as_str(), *port)).await?),
        WebDialAddr::Ipv6 { ip, port, zone } => {
            let scope_id = match zone {
                Some(z) => resolve_ipv6_zone(z)?,
                None => 0,
            };
            let addr = std::net::SocketAddr::V6(std::net::SocketAddrV6::new(*ip, *port, 0, scope_id));
            Ok(TcpStream::connect(addr).await?)
        }
    }
}

fn parse_web_connect_target(bare: &str, tls: bool) -> Result<WebConnectTarget> {
    let default_port = if tls { 443 } else { 80 };
    if let Some(after) = bare.strip_prefix('[') {
        let Some((inside, rest)) = after.split_once(']') else {
            return Err(Error::Protocol(format!("unclosed '[' in {bare}")));
        };
        let (port, explicit_port) = if rest.is_empty() {
            (default_port, None)
        } else if let Some(p) = rest.strip_prefix(':') {
            let parsed = parse_ssh_port(p)?;
            (parsed, Some(p))
        } else {
            return Err(Error::Protocol(format!("unexpected characters after ']' in {bare}")));
        };
        let (ip_part, zone) = match inside.split_once('%') {
            Some((ip, raw_zone)) => {
                // RFC 6874 requires `%` in URL IPv6 zone IDs to be encoded as `%25` (e.g. `[::1%25lo]`).
                let Some(encoded) = raw_zone.strip_prefix("25") else {
                    return Err(Error::Protocol(format!("invalid IPv6 zone escape in {bare} (use %25)")));
                };
                let zone = percent_decode(encoded)?;
                if zone.is_empty() {
                    return Err(Error::Protocol(format!("empty IPv6 zone in {bare}")));
                }
                (ip, Some(zone))
            }
            None => (inside, None),
        };
        let ip: std::net::Ipv6Addr =
            ip_part.parse().map_err(|_| Error::Protocol(format!("invalid IPv6 address {ip_part:?}")))?;
        let http_hostport = match explicit_port {
            Some(p) => format!("[{ip_part}]:{p}"),
            None => format!("[{ip_part}]"),
        };
        return Ok(WebConnectTarget {
            dial: WebDialAddr::Ipv6 { ip, port, zone },
            tls_host: ip_part.to_string(),
            http_hostport,
        });
    }
    let (host, port) = if has_port(bare) {
        let (h, p) = bare.rsplit_once(':').unwrap();
        let parsed = parse_ssh_port(p)?;
        (h, parsed)
    } else {
        (bare, default_port)
    };
    if host.is_empty() {
        return Err(Error::Protocol(format!("no host in {bare}")));
    }
    Ok(WebConnectTarget {
        dial: WebDialAddr::HostPort(host.to_string(), port),
        tls_host: host.to_string(),
        http_hostport: bare.to_string(),
    })
}

fn has_port(hostport: &str) -> bool {
    let bare = hostport.rsplit('@').next().unwrap_or(hostport);
    if let Some(rest) = bare.strip_prefix('[') {
        return rest.split(']').nth(1).is_some_and(|p| p.starts_with(':'));
    }
    bare.rsplit_once(':').is_some_and(|(_, p)| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

/// Extract `(host, was_bracketed)` from an `Endpoint::Web` `base` (`http(s)://...`).
fn split_web_host(base: &str) -> Option<(&str, bool)> {
    let rest = base.strip_prefix("https://").or_else(|| base.strip_prefix("http://"))?;
    let hostport = rest.split('/').next().unwrap_or(rest);
    let bare = hostport.rsplit('@').next().unwrap_or(hostport);
    if let Some(after) = bare.strip_prefix('[') {
        let (v6, _) = after.split_once(']')?;
        return (!v6.is_empty()).then_some((v6, true));
    }
    let host = if has_port(bare) { bare.rsplit_once(':').map_or(bare, |(h, _)| h) } else { bare };
    (!host.is_empty()).then_some((host, false))
}

fn is_non_public_v4(ip: std::net::Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || (a == 100 && (64..=127).contains(&b))
}

fn is_non_public_v6(ip: std::net::Ipv6Addr) -> bool {
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_unique_local()
        || ip.is_unicast_link_local()
        || ip.to_ipv4_mapped().is_some_and(is_non_public_v4)
}

fn shorten_host_name(host: &str, bracketed: bool) -> String {
    if bracketed || host.contains(':') || host.parse::<std::net::IpAddr>().is_ok() {
        return host.to_string();
    }
    host.split('.').next().filter(|s| !s.is_empty()).unwrap_or(host).to_string()
}

fn parse_ssh_port(p: &str) -> Result<u16> {
    if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::Protocol(format!("bad port {p}")));
    }
    match p.parse::<u16>() {
        Ok(port) if port > 0 => Ok(port),
        _ => Err(Error::Protocol(format!("bad port {p}"))),
    }
}

fn parse_ssh(rest: &str) -> Result<Endpoint> {
    let (authority, socket) = match rest.find('/') {
        Some(i) => (&rest[..i], Some(rest[i..].to_string())),
        None => (rest, None),
    };
    if authority.is_empty() {
        return Err(Error::Protocol("no host in ssh address".into()));
    }
    let (user, hostport) = match authority.rsplit_once('@') {
        Some((u, hp)) => {
            if u.is_empty() {
                return Err(Error::Protocol("empty user in ssh address".into()));
            }
            if u.contains(['[', ']']) {
                return Err(Error::Protocol(format!("misplaced bracket in ssh address: {authority}")));
            }
            (Some(u), hp)
        }
        None => (None, authority),
    };
    if hostport.is_empty() {
        return Err(Error::Protocol("no host in ssh address".into()));
    }
    let (host, port) = if let Some(after) = hostport.strip_prefix('[') {
        let Some((h, rest_port)) = after.split_once(']') else {
            return Err(Error::Protocol(format!("unclosed '[' in ssh address: {authority}")));
        };
        if h.is_empty() || h.contains(['[', ']']) {
            return Err(Error::Protocol(format!("bad ssh host: {authority}")));
        }
        let port = if rest_port.is_empty() {
            None
        } else if let Some(p) = rest_port.strip_prefix(':') {
            Some(parse_ssh_port(p)?)
        } else {
            return Err(Error::Protocol(format!("unexpected characters after ']' in ssh address: {authority}")));
        };
        (h, port)
    } else {
        if hostport.contains(['[', ']']) {
            return Err(Error::Protocol(format!("misplaced bracket in ssh address: {authority}")));
        }
        match hostport.rsplit_once(':') {
            Some((h, p)) => {
                if h.contains(':') {
                    return Err(Error::Protocol(format!("bracket IPv6 ssh hosts as [{hostport}]")));
                }
                (h, Some(parse_ssh_port(p)?))
            }
            None => (hostport, None),
        }
    };
    if host.is_empty() {
        return Err(Error::Protocol("no host in ssh address".into()));
    }
    if host.starts_with('-') {
        return Err(Error::Protocol(format!("ssh host can't start with '-': {host}")));
    }
    let target = match user {
        Some(u) => format!("{u}@{host}"),
        None => host.to_string(),
    };
    check_ssh_target(&target)?;
    if let Some(s) = &socket {
        check_ssh_socket(s)?;
    }
    Ok(Endpoint::Ssh { target, port, socket })
}

/// An ssh destination that ssh can't mistake for an option and that holds
/// nothing a shell or ssh_config token would split or expand.
fn check_ssh_target(target: &str) -> Result<()> {
    if target.is_empty() {
        return Err(Error::Protocol("no host in ssh address".into()));
    }
    if target.starts_with('-') {
        return Err(Error::Protocol(format!("ssh host can't start with '-': {target}")));
    }
    if target.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(Error::Protocol(format!("ssh host can't hold spaces or control characters: {target:?}")));
    }
    Ok(())
}

/// A remote socket path. Quoting makes any character safe for the remote
/// shell, but a newline or other control character could still end the
/// command early in some login shells, so those are refused.
fn check_ssh_socket(socket: &str) -> Result<()> {
    if socket.chars().any(char::is_control) {
        return Err(Error::Protocol(format!("ssh socket path can't hold control characters: {socket:?}")));
    }
    Ok(())
}

/// Quote `s` as one word for a POSIX shell: wrap it in single quotes and
/// write each `'` inside as `'\''`.
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// ssh's stdin and stdout as one duplex stream. The child dies with it.
pub(crate) struct ChildIo {
    #[allow(dead_code)]
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
}

impl AsyncRead for ChildIo {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stdout).poll_read(cx, buf)
    }
}

impl AsyncWrite for ChildIo {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stdin).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stdin).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stdin).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_addresses() {
        assert_eq!(Endpoint::parse("/tmp/x.sock").unwrap(), vec![Endpoint::Unix("/tmp/x.sock".into())]);
        assert_eq!(
            Endpoint::parse("ssh://me@box:2222/run/rex.sock").unwrap(),
            vec![Endpoint::Ssh { target: "me@box".into(), port: Some(2222), socket: Some("/run/rex.sock".into()) }]
        );
        assert_eq!(
            Endpoint::parse("ssh://box").unwrap(),
            vec![Endpoint::Ssh { target: "box".into(), port: None, socket: None }]
        );
        assert_eq!(Endpoint::parse("https://rex.tail1.ts.net").unwrap(), vec![Endpoint::Web {
            base: "https://rex.tail1.ts.net".into()
        }]);
        assert_eq!(Endpoint::parse("studio:7297").unwrap().len(), 2);
        assert_eq!(Endpoint::parse("studio").unwrap().len(), 3);
    }

    #[test]
    fn addresses_round_trip() {
        for a in [
            "unix:///tmp/x.sock",
            "unix:///tmp/edge%20socket.sock",
            "unix:///tmp/a%2520b.sock",
            "ssh://me@box:2222/run/rex.sock",
            "ssh://box",
            "ssh://me@[::1]:22",
            "https://rex.tail1.ts.net",
        ] {
            let parsed = Endpoint::parse(a).unwrap();
            assert_eq!(parsed[0].address(), a);
            assert_eq!(Endpoint::parse(&parsed[0].address()).unwrap(), parsed);
        }
        assert_eq!(
            Endpoint::parse("unix:///tmp/edge%20socket.sock").unwrap(),
            vec![Endpoint::Unix("/tmp/edge socket.sock".into())]
        );
        assert_eq!(
            Endpoint::parse("unix:///tmp/edge socket.sock").unwrap(),
            vec![Endpoint::Unix("/tmp/edge socket.sock".into())]
        );
        assert_eq!(
            Endpoint::parse("unix:///tmp/caf%C3%A9.sock").unwrap(),
            vec![Endpoint::Unix("/tmp/café.sock".into())]
        );
        // Raw filesystem paths are literal, not percent-decoded.
        assert_eq!(
            Endpoint::parse("/tmp/edge%20socket.sock").unwrap(),
            vec![Endpoint::Unix("/tmp/edge%20socket.sock".into())]
        );
        for bad in [
            "unix://",
            "unix://host/tmp/x.sock",
            "unix:///tmp/a%ZZ.sock",
            "unix:///tmp/a%2.sock",
            "unix:///tmp/a%00b.sock",
            "unix:///tmp/edge.sock?x=1",
            "unix:///tmp/edge.sock#frag",
            "ws://127.0.0.1:7297/edge",
            "ws://review@127.0.0.1:7297/edge",
            "wss://127.0.0.1:7297/edge",
            "wss://review@127.0.0.1:7297/edge",
        ] {
            assert!(Endpoint::parse(bad).is_err(), "{bad:?} should be rejected");
        }
        assert_eq!(Endpoint::parse("ssh://r90@[::1]:2222").unwrap()[0].display(), "ssh://r90@[::1]:2222");
        assert_eq!(Endpoint::parse("/tmp/x.sock").unwrap()[0].display(), "/tmp/x.sock");
        assert_eq!(Endpoint::parse("unix:///tmp/edge%20socket.sock").unwrap()[0].display(), "/tmp/edge socket.sock");
    }

    #[test]
    fn refuses_hostile_ssh_targets() {
        for bad in [
            "ssh://-oProxyCommand=touch$IFS/tmp/pwned",
            "ssh://-oProxyCommand=x@box",
            "ssh://-p:22",
            "ssh://[-oProxyCommand=x]:22",
            "ssh://r91@[::1]:65536",
            "ssh://someone@[::1]:0",
            "ssh://box:0",
            "ssh://r95@[::1]:+22/tmp/rex.sock",
            "ssh://box:+22",
            "ssh://r92@[::]1:2233/tmp/rex.sock",
            "ssh://r92@[::1",
            "ssh://r92@foo[bar]",
            "ssh://r92@foo]:22",
            "ssh://r92@[[::1]]:22",
            "ssh://r92@::1:22",
            "ssh://@box",
            "ssh://me@",
            "ssh://me@:22",
            "ssh://me@-oProxyCommand=x",
            "ssh://[::1]:abc",
            "ssh://[::1]:",
            "ssh://box:65536",
            "ssh://box\tname",
            "ssh://box\nname",
            "ssh://me@box/run/rex\n.sock",
        ] {
            assert!(Endpoint::parse(bad).is_err(), "{bad:?} should be refused");
        }
        // Built by hand, past the parser: ssh_stdio checks again.
        let ep = Endpoint::Ssh { target: "-oProxyCommand=x".into(), port: None, socket: None };
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        assert!(rt.block_on(ep.ssh_stdio(None)).is_err());
    }

    /// Run `cmd` the way the remote login shell would, with `rex` stubbed
    /// out to print its arguments one per line.
    fn run_remote(cmd: &str) -> Vec<String> {
        static RUNS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("rex-client-quote-{}-{run}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rex = dir.join("rex");
        std::fs::write(&rex, "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&rex, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:/usr/bin:/bin", dir.display());
        let out = std::process::Command::new("/bin/sh").arg("-c").arg(cmd).env("PATH", path).output().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().lines().map(str::to_string).collect()
    }

    #[test]
    fn socket_path_reaches_rex_as_one_word() {
        assert_eq!(run_remote(&remote_command(None)), ["__internal", "dial-stdio"]);
        for socket in [
            "/run/rex.sock",
            "/tmp/a b.sock",
            "/tmp/$(touch /tmp/pwned).sock",
            "/tmp/`id`.sock",
            "/tmp/x;id",
            "/tmp/it's.sock",
            "/tmp/'; id; '",
            "/tmp/\"$HOME\"\\.sock",
        ] {
            assert_eq!(run_remote(&remote_command(Some(socket))), ["__internal", "dial-stdio", "-S", socket]);
        }
    }

    #[test]
    fn quotes_for_sh() {
        assert_eq!(shell_quote("plain"), "'plain'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn classifies_public_cleartext_addresses() {
        for open in [
            "http://[2001:db8::1]:7297",
            "[2001:db8::1]",
            "[2001:db8::1]:7297",
            "http://[::ffff:198.51.100.1]:7297",
            "http://[::ffff:c633:6401]:7297",
            "http://203.0.113.5:7297",
            "203.0.113.5",
            "http://100.128.0.1:7297",
            "http://172.32.0.1:7297",
            "http://example.com:7297",
            "example.com",
            "host:7297",
        ] {
            assert!(Endpoint::address_looks_open(open), "{open:?} should warn as open");
        }
        for safe in [
            "",
            "/tmp/rex.sock",
            "unix:///tmp/rex.sock",
            "ssh://me@[2001:db8::1]",
            "https://[2001:db8::1]:7297",
            "http://[::1]:50372",
            "http://[::01]:50372",
            "[::01]",
            "http://[0:0:0:0:0:0:0:1]:7297",
            "http://[::ffff:127.0.0.1]:7297",
            "http://[::ffff:7f00:1]:7297",
            "http://[::ffff:100.64.0.1]:7297",
            "http://[fd7a:115c:a1e0::1]:7297",
            "http://[fe80::1%25eth0]:7297",
            "http://[::]:7297",
            "http://127.0.0.1:7297",
            "http://10.0.0.5:7297",
            "http://172.16.0.1:7297",
            "http://172.31.255.254:7297",
            "http://192.168.1.1:7297",
            "http://100.64.0.1:7297",
            "http://100.127.255.254:7297",
            "http://169.254.1.1:7297",
            "http://0.0.0.0:7297",
            "http://localhost:7297",
            "http://localhost.:7297",
            "studio.tail1234.ts.net",
            "http://studio.tail1234.ts.net:7297",
            "http://box.local:7297",
            "http://[2001:db8::1",
        ] {
            assert!(!Endpoint::address_looks_open(safe), "{safe:?} should not warn as open");
        }
    }

    #[test]
    fn guesses_default_host_names() {
        assert_eq!(Endpoint::guess_name("http://[::01]:50372"), "::01");
        assert_eq!(Endpoint::guess_name("[::1]"), "::1");
        assert_eq!(Endpoint::guess_name("https://[2001:db8::1]:7297"), "2001:db8::1");
        assert_eq!(Endpoint::guess_name("http://[::ffff:127.0.0.1]:7297"), "::ffff:127.0.0.1");
        assert_eq!(Endpoint::guess_name("ssh://me@[2001:db8::1]:22/run/rex.sock"), "2001:db8::1");
        assert_eq!(Endpoint::guess_name("http://192.168.1.5:7297"), "192.168.1.5");
        assert_eq!(Endpoint::guess_name("studio.tail1234.ts.net"), "studio");
        assert_eq!(Endpoint::guess_name("ssh://me@box.example.com:2222"), "box");
        assert_eq!(Endpoint::guess_name("/run/user/1000/rex/server.sock"), "rex");
        assert_eq!(Endpoint::guess_name("unix:///tmp/custom.sock"), "custom");
        assert_eq!(Endpoint::guess_name("unix:///tmp/edge%20socket.sock"), "edge socket");
        assert_eq!(Endpoint::guess_name("unix:///"), "socket");
        assert_eq!(Endpoint::guess_name(""), "");
    }

    #[test]
    #[allow(clippy::result_large_err)]
    fn sends_account_selector_subprotocol_and_validates_accounts() {
        for bad in [
            "http://@127.0.0.1:7297",
            "http://a:b@127.0.0.1:7297",
            "http://bad,acct@127.0.0.1:7297",
            "http://-a@127.0.0.1:7297",
            "http://a$b@127.0.0.1:7297",
            "http://%ZZ@127.0.0.1:7297",
            "http://%2f@127.0.0.1:7297",
            "http://127.0.0.1:7297/edge?x=1",
            "http://127.0.0.1:7297/edge#frag",
            "http://127.0.0.1:7297/bad%ZZ",
            "127.0.0.1:7297/edge",
            "build-user@",
        ] {
            assert!(Endpoint::parse(bad).is_err(), "{bad:?} should be rejected");
        }
        assert_eq!(
            Endpoint::parse("http://127.0.0.1:7297/edge/").unwrap(),
            vec![Endpoint::Web { base: "http://127.0.0.1:7297/edge".into() }]
        );
        assert_eq!(
            Endpoint::parse("http://127.0.0.1:7297/").unwrap(),
            vec![Endpoint::Web { base: "http://127.0.0.1:7297".into() }]
        );
        assert_eq!(
            Endpoint::parse("http://%72%39%36@127.0.0.1:7297/edge/").unwrap(),
            vec![Endpoint::Web { base: "http://r96@127.0.0.1:7297/edge".into() }]
        );
        assert_eq!(
            Endpoint::parse("http://127.0.0.1:7297/team one/").unwrap(),
            vec![Endpoint::Web { base: "http://127.0.0.1:7297/team%20one".into() }]
        );
        assert_eq!(
            Endpoint::parse("http://127.0.0.1:7297/café").unwrap(),
            vec![Endpoint::Web { base: "http://127.0.0.1:7297/caf%C3%A9".into() }]
        );
        assert_eq!(
            Endpoint::parse("http://127.0.0.1:7297/caf%C3%A9").unwrap(),
            vec![Endpoint::Web { base: "http://127.0.0.1:7297/caf%C3%A9".into() }]
        );
        assert_eq!(
            Endpoint::parse("http://127.0.0.1:7297/a%25b").unwrap(),
            vec![Endpoint::Web { base: "http://127.0.0.1:7297/a%25b".into() }]
        );
        assert!(!Endpoint::address_looks_open("http://127.0.0.1:7297/edge"));
        assert!(Endpoint::address_looks_open("http://203.0.113.5:7297/edge"));
        assert_eq!(Endpoint::guess_name("http://%72%39%36@studio.example.com:7297/edge"), "studio");

        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = tokio::spawn(async move {
                let mut seen = Vec::new();
                for _ in 0..4 {
                    let (stream, _) = listener.accept().await.unwrap();
                    let mut seen_path = String::new();
                    let mut seen_proto = String::new();
                    let mut seen_host = String::new();
                    let mut seen_auth = false;
                    let _ws = tokio_tungstenite::accept_hdr_async(
                        stream,
                        |req: &tokio_tungstenite::tungstenite::handshake::server::Request,
                         mut resp: tokio_tungstenite::tungstenite::handshake::server::Response| {
                            seen_path = req.uri().path().to_string();
                            seen_proto = req
                                .headers()
                                .get("sec-websocket-protocol")
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or_default()
                                .to_string();
                            seen_host = req
                                .headers()
                                .get("host")
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or_default()
                                .to_string();
                            seen_auth = req.headers().contains_key("authorization");
                            resp.headers_mut().insert("Sec-WebSocket-Protocol", "rex.control.v1".parse().unwrap());
                            Ok(resp)
                        },
                    )
                    .await
                    .unwrap();
                    seen.push((seen_path, seen_proto, seen_host, seen_auth));
                }
                seen
            });

            let ep1 = Endpoint::parse(&format!("http://build-user@127.0.0.1:{port}/edge/")).unwrap().remove(0);
            let _c1 = ep1.websocket("/api/control", "rex.control.v1").await.unwrap();
            let ep2 = Endpoint::parse(&format!("http://%72%39%36@127.0.0.1:{port}/edge/sub")).unwrap().remove(0);
            let _c2 = ep2.websocket("/api/control", "rex.control.v1").await.unwrap();
            let ep3 = Endpoint::parse(&format!("http://127.0.0.1:{port}/team one")).unwrap().remove(0);
            let _c3 = ep3.websocket("/api/control", "rex.control.v1").await.unwrap();
            let ep4 = Endpoint::parse(&format!("http://127.0.0.1:{port}/café")).unwrap().remove(0);
            let _c4 = ep4.websocket("/api/control", "rex.control.v1").await.unwrap();

            let seen = server.await.unwrap();
            assert_eq!(seen[0], ("/edge/api/control".into(), "rex.control.v1,rex.as.build-user".into(), format!("127.0.0.1:{port}"), false));
            assert_eq!(seen[1], ("/edge/sub/api/control".into(), "rex.control.v1,rex.as.r96".into(), format!("127.0.0.1:{port}"), false));
            assert_eq!(seen[2], ("/team%20one/api/control".into(), "rex.control.v1".into(), format!("127.0.0.1:{port}"), false));
            assert_eq!(seen[3], ("/caf%C3%A9/api/control".into(), "rex.control.v1".into(), format!("127.0.0.1:{port}"), false));
        });
    }

    #[test]
    #[allow(clippy::result_large_err)]
    fn connects_ipv6_zone_and_uppercase_schemes() {
        assert_eq!(
            Endpoint::parse("HTTP://127.0.0.1:7297/edge").unwrap(),
            vec![Endpoint::Web { base: "http://127.0.0.1:7297/edge".into() }]
        );
        assert_eq!(
            Endpoint::parse("HTTPS://rex.tail1.ts.net/edge/").unwrap(),
            vec![Endpoint::Web { base: "https://rex.tail1.ts.net/edge".into() }]
        );
        assert_eq!(
            Endpoint::parse("SSH://me@box:2222/run/rex.sock").unwrap(),
            vec![Endpoint::Ssh { target: "me@box".into(), port: Some(2222), socket: Some("/run/rex.sock".into()) }]
        );
        assert_eq!(
            Endpoint::parse("UNIX:///tmp/x.sock").unwrap(),
            vec![Endpoint::Unix("/tmp/x.sock".into())]
        );
        assert!(Endpoint::address_looks_open("HTTP://[2001:db8::1]:7297/edge"));
        assert!(!Endpoint::address_looks_open("http://[::1%25lo]:7297/edge"));
        assert!(Endpoint::parse("http://[::1%25]:7297").is_err());
        assert!(Endpoint::parse("http://[::1%lo]:7297/edge").is_err());
        assert!(Endpoint::parse("[::1%lo]:7297").is_err());

        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("[::1]:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = tokio::spawn(async move {
                let mut seen = Vec::new();
                for _ in 0..2 {
                    let (stream, _) = listener.accept().await.unwrap();
                    let mut seen_path = String::new();
                    let mut seen_host = String::new();
                    let _ws = tokio_tungstenite::accept_hdr_async(
                        stream,
                        |req: &tokio_tungstenite::tungstenite::handshake::server::Request,
                         mut resp: tokio_tungstenite::tungstenite::handshake::server::Response| {
                            seen_path = req.uri().path().to_string();
                            seen_host = req
                                .headers()
                                .get("host")
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or_default()
                                .to_string();
                            resp.headers_mut().insert("Sec-WebSocket-Protocol", "rex.control.v1".parse().unwrap());
                            Ok(resp)
                        },
                    )
                    .await
                    .unwrap();
                    seen.push((seen_path, seen_host));
                }
                seen
            });

            let ep1 = Endpoint::parse(&format!("http://[::1%25lo]:{port}/edge")).unwrap().remove(0);
            let _c1 = ep1.websocket("/api/control", "rex.control.v1").await.unwrap();
            let ep2 = Endpoint::parse(&format!("HTTP://[::1]:{port}/edge")).unwrap().remove(0);
            let _c2 = ep2.websocket("/api/control", "rex.control.v1").await.unwrap();

            let seen = server.await.unwrap();
            assert_eq!(seen[0], ("/edge/api/control".into(), format!("[::1]:{port}")));
            assert_eq!(seen[1], ("/edge/api/control".into(), format!("[::1]:{port}")));
        });
    }

    #[test]
    fn ssh_agent_probe_times_out_on_stalled_socket() {
        let sock_path = PathBuf::from(format!("/tmp/la-ag-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock_path);
        let listener = std::os::unix::net::UnixListener::bind(&sock_path).unwrap();
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done_bg = done.clone();
        let handle = std::thread::spawn(move || {
            // Accept one connection and hold it open without replying until the test finishes.
            let _conn = listener.accept();
            while !done_bg.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        });
        let start = std::time::Instant::now();
        let status = probe_ssh_agent("custom", sock_path.to_str().unwrap());
        let elapsed = start.elapsed();
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(elapsed < std::time::Duration::from_secs(3), "probe took too long: {elapsed:?}");
        assert!(status.contains("Timed out") || status.contains("not installed"), "unexpected status: {status}");
        let _ = handle.join();
        let _ = std::fs::remove_file(&sock_path);
    }

    #[test]
    fn builds_rustls_connector_and_parses_server_names() {
        assert!(tls_connector().is_ok());
        for host in ["example.ts.net", "127.0.0.1", "::1"] {
            assert!(
                rustls::pki_types::ServerName::try_from(host.to_string()).is_ok(),
                "expected valid TLS server name for {host}"
            );
        }
    }
}
