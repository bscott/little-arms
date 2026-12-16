//! Interactive OpenSSH authentication is confined to control handshakes.
//! Each attempt has a private socket and an independent cancellation path.
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use cxx_qt::{CxxQtThread, CxxQtType};
use cxx_qt_lib::QString;
use rex_client::{ClientInfo, Control, Endpoint, Error, Event, SshAuth, Welcome};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{mpsc, oneshot};

use super::qobject;

const MAX_PROMPT: usize = 16 * 1024;
const MAX_REPLY: usize = 1024;
pub(super) const CANCELED: &str = "sign-in canceled";

/// OpenSSH runs us once per question. Never enter Qt or pass the response
/// through process arguments, files, environment variables or a Rex call.
pub(crate) fn askpass(socket: OsString) -> io::Result<()> {
    let prompt = std::env::args_os()
        .nth(1)
        .ok_or(io::ErrorKind::InvalidInput)?;
    let peer = std::os::unix::net::UnixStream::connect(socket)?;
    let notice = std::env::var("SSH_ASKPASS_PROMPT").is_ok_and(|v| v == "none");
    exchange(peer, &prompt.to_string_lossy(), notice, io::stdout())
}

fn exchange(
    mut peer: std::os::unix::net::UnixStream,
    prompt: &str,
    notice: bool,
    mut out: impl Write,
) -> io::Result<()> {
    if prompt.len() > MAX_PROMPT {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    peer.write_all(&[notice as u8])?;
    peer.write_all(prompt.as_bytes())?;
    peer.shutdown(std::net::Shutdown::Write)?;
    let mut reply = Vec::new();
    peer.take((MAX_REPLY + 2) as u64).read_to_end(&mut reply)?;
    if reply.len() > MAX_REPLY + 1
        || !reply.ends_with(b"\n")
        || reply[..reply.len() - 1]
            .iter()
            .any(|c| matches!(c, b'\r' | b'\n' | 0))
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    out.write_all(&reply)
}

struct Attempt {
    qt: CxxQtThread<qobject::Workspace>,
    dir: PathBuf,
    id: String,
    host: String,
    answers: mpsc::UnboundedSender<Option<String>>,
    shown: bool,
}

impl Attempt {
    fn show(&mut self, banner: &[u8], question: &str) {
        let (id, host, answers) = (self.id.clone(), self.host.clone(), self.answers.clone());
        let message = QString::from(&plain_text(banner));
        let question = QString::from(question);
        self.shown = true;
        let _ = self.qt.queue(move |mut ws| {
            ws.as_mut()
                .rust_mut()
                .ssh_answers
                .insert(id.clone(), answers);
            ws.ssh_prompt(QString::from(&id), QString::from(&host), message, question);
        });
    }
}

impl Drop for Attempt {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.dir.join("ask"));
        let _ = std::fs::remove_dir(&self.dir);
        if self.shown {
            let id = self.id.clone();
            let _ = self.qt.queue(move |mut ws| {
                ws.as_mut().rust_mut().ssh_answers.remove(&id);
                ws.ssh_prompt(
                    QString::from(&id),
                    QString::default(),
                    QString::default(),
                    QString::default(),
                );
            });
        }
    }
}

fn plain_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .chars()
        .filter(|c| {
            matches!(c, '\n' | '\t')
                || (!c.is_control()
                    && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        })
        .collect()
}

// An ordinary login banner or diagnostic with a help link should never
// interrupt a background reconnect or turn a later failure into a manual retry.
fn requests_approval(banner: &[u8]) -> bool {
    let text = String::from_utf8_lossy(banner).to_ascii_lowercase();
    let mut previous_instruction = false;
    for line in text.lines() {
        let message = line.trim_start_matches([' ', '#', '\t']);
        let instruction = message.contains("waiting for approval")
            || message.contains("tailscale ssh requires an additional check")
            || message.contains("approve this")
            || ["to authenticate", "to sign in", "to log in", "to approve"]
                .iter()
                .any(|phrase| {
                    message.starts_with(phrase)
                        || (message.contains(phrase)
                            && (message.contains("visit ") || message.contains("open ")))
                });
        if (instruction || previous_instruction) && line.contains("https://") {
            return true;
        }
        previous_instruction = instruction;
    }
    false
}

fn parent_pid(dir: &Path) -> io::Result<u32> {
    let status = std::fs::read_to_string(dir.join("status"))?;
    status
        .lines()
        .find_map(|s| s.strip_prefix("PPid:"))
        .and_then(|p| p.trim().parse().ok())
        .ok_or(io::ErrorKind::InvalidData.into())
}

/// Only our own askpass executable may ask on behalf of this connection.
/// For ProxyJump, each intermediate process must be the same OpenSSH
/// executable running a stdio forward. A shell or other descendant fails.
fn is_helper(peer: &UnixStream, ssh: u32) -> io::Result<bool> {
    let cred = peer.peer_cred()?;
    let Some(pid) = cred.pid().and_then(|pid| u32::try_from(pid).ok()) else {
        return Ok(false);
    };
    verify_helper(Path::new("/proc"), pid, ssh, cred.uid())
}

fn verify_helper(proc: &Path, pid: u32, ssh: u32, uid: u32) -> io::Result<bool> {
    let same_exe = |dir: &Path, expected: &std::fs::Metadata| -> io::Result<bool> {
        let exe = std::fs::metadata(dir.join("exe"))?;
        Ok(exe.ino() == expected.ino()
            && exe.dev() == expected.dev()
            && std::fs::metadata(dir)?.uid() == uid)
    };
    let helper = proc.join(pid.to_string());
    let root = proc.join(ssh.to_string());
    if uid != std::fs::metadata(proc.join("self"))?.uid()
        || uid != std::fs::metadata(&root)?.uid()
        || !same_exe(&helper, &std::fs::metadata(proc.join("self/exe"))?)?
    {
        return Ok(false);
    }
    let mut parent = parent_pid(&helper)?;
    let client = std::fs::metadata(root.join("exe"))?;
    for _ in 0..16 {
        if parent == ssh {
            return Ok(true);
        }
        let jump = proc.join(parent.to_string());
        if parent <= 1 || !same_exe(&jump, &client)? {
            return Ok(false);
        }
        let argv = std::fs::read(jump.join("cmdline"))?;
        if !argv.split(|b| *b == 0).any(|arg| arg == b"-W") {
            return Ok(false);
        }
        parent = parent_pid(&jump)?;
    }
    Ok(false)
}

pub(super) async fn connect(
    qt: &CxxQtThread<qobject::Workspace>,
    endpoint: &Endpoint,
    info: ClientInfo,
) -> rex_client::Result<(Control, Welcome, mpsc::UnboundedReceiver<Event>)> {
    if !matches!(endpoint, Endpoint::Ssh { .. }) {
        return Control::connect(endpoint, info).await;
    }
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed).to_string();
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join(format!("la-ssh-{}-{id}", std::process::id()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let (answers, mut replies) = mpsc::unbounded_channel();
    let mut ui = Attempt {
        qt: qt.clone(),
        dir,
        id,
        host: endpoint.display(),
        answers,
        shown: false,
    };
    let socket = ui.dir.join("ask");
    let listener = UnixListener::bind(&socket)?;
    let (started, ready) = oneshot::channel();
    let connecting = Control::connect_with_auth(endpoint, info, Some(SshAuth { socket, started }));
    tokio::pin!(connecting);
    let (pid, mut stderr) = tokio::select! {
        result = &mut connecting => return result,
        child = ready => child.map_err(|_| Error::Closed)?,
    };
    let mut banner = Vec::new();
    let mut chunk = [0u8; 1024];
    let mut reading = true;
    let mut question = String::new();
    let mut helper: Option<UnixStream> = None;
    let mut interactive = false;
    let deadline = tokio::time::sleep(Duration::from_secs(20));
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            result = &mut connecting => {
                if result.is_ok() {
                    tokio::spawn(async move { let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await; });
                } else if interactive {
                    return Err(Error::SshApproval("sign-in failed"));
                }
                return result;
            }
            _ = &mut deadline => return Err(if interactive {
                Error::SshApproval("approval timed out")
            } else {
                Error::Timeout("SSH connection".into())
            }),
            read = stderr.read(&mut chunk), if reading => {
                let n = read.unwrap_or(0);
                reading = n > 0;
                if !reading || banner.len() >= MAX_PROMPT { continue; }
                banner.extend_from_slice(&chunk[..n.min(MAX_PROMPT - banner.len())]);
                // Approval services (e.g. Tailscale SSH) send a URL in
                // a banner without a password prompt.
                if !interactive && requests_approval(&banner) {
                    interactive = true;
                    deadline.as_mut().reset(tokio::time::Instant::now() + Duration::from_secs(180));
                }
                // A saved host may be unreachable for hours. Its automatic
                // reconnects must never repeatedly interrupt terminal input.
                if interactive { ui.show(&banner, &question); }
            }
            accepted = listener.accept(), if helper.is_none() => {
                let (mut peer, _) = accepted?;
                if !is_helper(&peer, pid).unwrap_or(false) { continue; }
                let mut request = Vec::new();
                (&mut peer).take((MAX_PROMPT + 2) as u64).read_to_end(&mut request).await?;
                if request.is_empty() || request.len() > MAX_PROMPT + 1 {
                    return Err(Error::SshApproval("could not read the question"));
                }
                interactive = true;
                deadline.as_mut().reset(tokio::time::Instant::now() + Duration::from_secs(180));
                if request[0] == 1 {
                    banner = request[1..].to_vec();
                    peer.write_all(b"\n").await?;
                } else {
                    question = plain_text(&request[1..]);
                    if question.trim().is_empty() { question = "SSH response".into(); }
                    helper = Some(peer);
                }
                ui.show(&banner, &question);
            }
            answer = replies.recv() => {
                let Some(Some(value)) = answer else { return Err(Error::SshApproval(CANCELED)) };
                let Some(mut peer) = helper.take() else { continue };
                if value.len() > MAX_REPLY || value.contains(['\r', '\n', '\0']) {
                    return Err(Error::SshApproval("response was invalid"));
                }
                peer.write_all(value.as_bytes()).await.map_err(|_| Error::SshApproval("sign-in ended"))?;
                peer.write_all(b"\n").await.map_err(|_| Error::SshApproval("sign-in ended"))?;
                question.clear();
                ui.show(&banner, "");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_approval_instructions_interrupt_automatic_reconnects() {
        for text in [
            "Welcome. See https://example.org/terms\nConnection closed",
            "For support visit https://example.org/support",
            "See https://example.org/docs\nUnable to authenticate",
            "Failed to authenticate. See https://example.org/help",
            "Waiting for approval at https:/",
        ] {
            assert!(!requests_approval(text.as_bytes()), "{text}");
        }
        for text in [
            "Waiting for approval at https://example.org/check",
            "# Tailscale SSH requires an additional check.\r\n# To authenticate, visit: https://login.tailscale.com/a/example",
            "TO SIGN IN, VISIT:\nhttps://example.org/verify",
        ] {
            assert!(requests_approval(text.as_bytes()), "{text}");
        }
    }

    #[test]
    fn proxy_jump_requires_the_same_ssh_and_an_unbroken_parent_chain() {
        use std::fs;
        let proc = std::env::temp_dir().join(format!("la-ssh-proc-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&proc).unwrap();
        for name in ["self", "20", "30", "40"] {
            fs::create_dir(proc.join(name)).unwrap();
        }
        // Our helper (40) was invoked by the jump client (30) of our ssh (20).
        fs::write(proc.join("self/exe"), "").unwrap();
        fs::hard_link(proc.join("self/exe"), proc.join("40/exe")).unwrap();
        fs::write(proc.join("40/status"), "PPid:\t30\n").unwrap();
        fs::write(proc.join("20/exe"), "").unwrap();
        fs::hard_link(proc.join("20/exe"), proc.join("30/exe")).unwrap();
        fs::write(proc.join("30/status"), "PPid:\t20\n").unwrap();
        fs::write(proc.join("30/cmdline"), b"ssh\0-W\0host:22\0jump\0").unwrap();
        let uid = fs::metadata(&proc).unwrap().uid();
        let valid = || verify_helper(&proc, 40, 20, uid).unwrap();
        assert!(valid());
        fs::write(proc.join("30/status"), "PPid:\t1\n").unwrap();
        assert!(!valid());
        fs::write(proc.join("30/status"), "PPid:\t20\n").unwrap();
        fs::write(proc.join("30/cmdline"), b"ssh\0other\0").unwrap();
        assert!(!valid());
        fs::write(proc.join("30/cmdline"), b"ssh\0-W\0host:22\0jump\0").unwrap();
        fs::remove_file(proc.join("30/exe")).unwrap();
        fs::write(proc.join("30/exe"), "").unwrap();
        assert!(!valid());
        fs::write(proc.join("40/status"), "PPid:\t20\n").unwrap();
        assert!(valid());
        fs::remove_dir_all(proc).unwrap();
    }

    #[test]
    fn askpass_only_answers_complete_single_line_replies() {
        for reply in [
            "ok\n",
            "",
            "cut off",
            "one\ntwo\n",
            "bad\r\n",
            "nul\0\n",
            &format!("{}\n", "x".repeat(MAX_REPLY + 1)),
        ] {
            let (peer, mut ui) = std::os::unix::net::UnixStream::pair().unwrap();
            let sent = std::thread::spawn(move || {
                let mut out = Vec::new();
                let ok = exchange(peer, "Line one\nLine two", false, &mut out).is_ok();
                (ok, out)
            });
            let mut request = Vec::new();
            ui.read_to_end(&mut request).unwrap();
            assert_eq!(request, b"\0Line one\nLine two");
            ui.write_all(reply.as_bytes()).unwrap();
            drop(ui);
            let (ok, out) = sent.join().unwrap();
            assert_eq!(ok, reply == "ok\n");
            assert_eq!(out, if ok { b"ok\n".as_slice() } else { &[] });
        }
    }

    #[tokio::test]
    async fn unrelated_local_process_cannot_request_an_answer() {
        let (peer, _other) = UnixStream::pair().unwrap();
        assert!(!is_helper(&peer, std::process::id()).unwrap_or(false));
    }
}
