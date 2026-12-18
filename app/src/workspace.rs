//! The session model QML binds to. A tokio runtime on its own thread owns
//! the control connection and the data streams; QML talks to it through
//! commands, and it publishes state back as JSON properties on the Qt thread.
//!
//! Like Rex.app, the client attaches to every session on the server so the
//! sidebar can list each session's tabs, and opens terminal streams only for
//! the session being shown. It does that for the local server and for every
//! remote host in the local server's host list; `hub` owns those connections,
//! reconnects them when they drop, and merges what they publish.

mod forward;
mod hub;
pub(crate) mod ssh;

use std::collections::{HashMap, HashSet};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QByteArray, QString};
use rex_client::{Control, Endpoint, Event};
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;

use crate::terminal_ffi;

const REX_INSTALLER: &str = "/usr/lib/little-arms/install-rex";
const PKEXEC: &str = "/usr/bin/pkexec";

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qbytearray.h");
        include!("cxx-qt-lib/qstring.h");
        type QByteArray = cxx_qt_lib::QByteArray;
        type QString = cxx_qt_lib::QString;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(QString, status)]
        #[qproperty(QString, session_id, cxx_name = "sessionId")]
        #[qproperty(QString, host_label, cxx_name = "hostLabel")]
        #[qproperty(QString, sessions_json, cxx_name = "sessionsJson")]
        #[qproperty(QString, view_json, cxx_name = "viewJson")]
        #[qproperty(QString, blocks_json, cxx_name = "blocksJson")]
        /// The host whose session is shown: "local" or a host list id.
        #[qproperty(QString, host_key, cxx_name = "hostKey")]
        /// Opaque identity of the connection that published the displayed view.
        #[qproperty(QString, host_connection, cxx_name = "hostConnection")]
        #[qproperty(QString, drops_json, cxx_name = "dropsJson")]
        /// Every host: the local server first, then the remote hosts from the
        /// local server's host list, with connection state and server.status.
        #[qproperty(QString, hosts_json, cxx_name = "hostsJson")]
        /// Non-empty when a `-e` launch command failed to start on the local server.
        #[qproperty(QString, launch_error, cxx_name = "launchError")]
        /// True while a `-e` launch command has not yet run on the local server.
        #[qproperty(bool, launch_pending, cxx_name = "launchPending")]
        /// This computer's hostname, used as the default client label.
        #[qproperty(QString, host_name, cxx_name = "hostName")]
        /// Default Tailscale hostname (`{hostname}-rex`), sanitized to a DNS label.
        #[qproperty(QString, default_tailscale_hostname, cxx_name = "defaultTailscaleHostname")]
        type Workspace = super::WorkspaceRust;

        #[qinvokable]
        fn start(self: Pin<&mut Workspace>, preferred_session: &QString, client_label: &QString, quick_host: &QString, linked: bool);
        #[qinvokable]
        #[cxx_name = "runAction"]
        fn run_action(self: Pin<&mut Workspace>, name: &QString, args_json: &QString);
        #[qinvokable]
        #[cxx_name = "focusBlock"]
        fn focus_block(self: Pin<&mut Workspace>, block_id: &QString);
        /// A click in a terminal: take it from another client, as typing does.
        #[qinvokable]
        #[cxx_name = "claimBlock"]
        fn claim_block(self: Pin<&mut Workspace>, block_id: &QString);
        #[qinvokable]
        #[cxx_name = "switchSession"]
        fn switch_session(self: Pin<&mut Workspace>, host: &QString, session_id: &QString, window_id: &QString);
        #[qinvokable]
        #[cxx_name = "sendKey"]
        fn send_key(self: Pin<&mut Workspace>, block_id: &QString, key_json: &QString);
        #[qinvokable]
        #[cxx_name = "writeText"]
        fn write_text(self: Pin<&mut Workspace>, block_id: &QString, text: &QString);
        #[qinvokable]
        #[cxx_name = "markEngaged"]
        fn mark_engaged(self: Pin<&mut Workspace>);
        #[qinvokable]
        #[cxx_name = "setPaneArea"]
        fn set_pane_area(self: Pin<&mut Workspace>, width: f64, height: f64);
        #[qinvokable]
        #[cxx_name = "writeToBlock"]
        fn write_to_block(self: Pin<&mut Workspace>, block_id: &QString, text: &QString);
        #[qinvokable]
        fn paste(self: Pin<&mut Workspace>, block_id: &QString, text: &QString);
        /// Upload a captured image only to the connection that displayed this pane.
        #[qinvokable]
        #[cxx_name = "uploadImage"]
        fn upload_image(self: Pin<&mut Workspace>, token: &QString, target_json: &QString, focus_revision: &QString, name: &QString, data: &QByteArray);
        #[qsignal]
        #[cxx_name = "imagePasteStatus"]
        fn image_paste_status(self: Pin<&mut Workspace>, token: QString, state: QString, message: QString);
        #[qinvokable]
        #[cxx_name = "dropFiles"]
        fn drop_files(self: Pin<&mut Workspace>, target_json: &QString, paths_json: &QString);
        #[qinvokable]
        #[cxx_name = "cancelDrop"]
        fn cancel_drop(self: Pin<&mut Workspace>, id: &QString);
        #[qsignal]
        #[cxx_name = "dropNotice"]
        fn drop_notice(self: Pin<&mut Workspace>, message: QString);
        #[qsignal]
        #[cxx_name = "splitBalanced"]
        fn split_balanced(self: Pin<&mut Workspace>, session_id: QString);
        #[qinvokable]
        #[cxx_name = "pasteTyped"]
        fn paste_typed(self: Pin<&mut Workspace>, block_id: &QString, text: &QString);
        #[qinvokable]
        #[cxx_name = "blockEvent"]
        fn block_event(self: Pin<&mut Workspace>, block_id: &QString, kind: &QString, payload_json: &QString);
        #[qinvokable]
        #[cxx_name = "resizeBlock"]
        fn resize_block(self: Pin<&mut Workspace>, block_id: &QString, cols: i32, rows: i32, cell_w: i32, cell_h: i32);
        #[qinvokable]
        #[cxx_name = "setTerminalTheme"]
        fn set_terminal_theme(self: Pin<&mut Workspace>, theme_json: &QString);
        /// Send a control method without waiting for its result.
        #[qinvokable]
        fn call(self: Pin<&mut Workspace>, method: &QString, params_json: &QString);
        /// Call a control method; the result arrives as `reply(id, ...)`.
        #[qinvokable]
        fn request(self: Pin<&mut Workspace>, id: &QString, method: &QString, params_json: &QString);
        #[qsignal]
        fn reply(self: Pin<&mut Workspace>, id: QString, ok: bool, result_json: QString);
        /// Another client asked us to perform one of our actions
        /// (`client.perform`, e.g. `rex do` aimed at this client's label).
        /// Answer with `client.reply` on the same host.
        #[qsignal]
        #[cxx_name = "performRequested"]
        fn perform_requested(self: Pin<&mut Workspace>, host_key: QString, request_json: QString);
        /// `call` on a given host ("local" or a host list id).
        #[qinvokable]
        #[cxx_name = "callHost"]
        fn call_host(self: Pin<&mut Workspace>, host: &QString, method: &QString, params_json: &QString);
        /// `request` on a given host; answers with `reply(id, ...)`.
        #[qinvokable]
        #[cxx_name = "requestHost"]
        fn request_host(self: Pin<&mut Workspace>, id: &QString, host: &QString, method: &QString, params_json: &QString);
        /// Try an address without saving it; answers with `reply(id, ok,
        /// {endpoint, status} or {error})`.
        #[qinvokable]
        #[cxx_name = "probeHost"]
        fn probe_host(self: Pin<&mut Workspace>, id: &QString, address: &QString);
        #[qsignal]
        #[cxx_name = "sshPrompt"]
        fn ssh_prompt(self: Pin<&mut Workspace>, id: QString, host: QString, message: QString, question: QString);
        #[qsignal]
        #[cxx_name = "sshRetry"]
        fn ssh_retry(self: Pin<&mut Workspace>, key: QString, message: QString);
        #[qinvokable]
        #[cxx_name = "answerSsh"]
        fn answer_ssh(self: Pin<&mut Workspace>, id: &QString, cancel: bool, answer: &QString);
        /// Ctrl+click on a link in a terminal. A localhost web link in a
        /// remote host's terminal is forwarded to this computer first; the
        /// result comes back as `linkReady`.
        #[qinvokable]
        #[cxx_name = "openLink"]
        fn open_link(self: Pin<&mut Workspace>, block_id: &QString, url: &QString);
        /// A link from `openLink` to open: `url` is where to go, through a
        /// forward when `original` was a remote host's localhost link.
        /// `forwarded` says a new forward started for it. With `error` set,
        /// nothing should open.
        #[qsignal]
        #[cxx_name = "linkReady"]
        fn link_ready(self: Pin<&mut Workspace>, host_key: QString, url: QString, original: QString, forwarded: bool, error: QString);
        /// The focused pane's program copied text (OSC 52) for the desktop
        /// clipboard.
        #[qsignal]
        #[cxx_name = "clipboardWritten"]
        fn clipboard_written(self: Pin<&mut Workspace>, block_id: QString, text: QString);
        /// Reconnect to a host now instead of waiting for the next retry.
        #[qinvokable]
        #[cxx_name = "retryHost"]
        fn retry_host(self: Pin<&mut Workspace>, host: &QString);
        /// Whether any parsed endpoint for `address` can connect over plain HTTP
        /// to a public host.
        #[qinvokable]
        #[cxx_name = "addressLooksOpen"]
        fn address_looks_open(&self, address: &QString) -> bool;
        /// Short default host name guessed from an address string.
        #[qinvokable]
        #[cxx_name = "guessHostName"]
        fn guess_host_name(&self, address: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "qrModules"]
        fn qr_modules(&self, text: &QString) -> QString;
        /// Dismiss a `-e` launch error overlay and continue into the workspace.
        #[qinvokable]
        #[cxx_name = "clearLaunchError"]
        fn clear_launch_error(self: Pin<&mut Workspace>);
        /// Configure which SSH agent `ssh://` hosts use (system, custom, none).
        #[qinvokable]
        #[cxx_name = "setSshAgent"]
        fn set_ssh_agent(&self, mode: &QString, custom_path: &QString);
        /// Probe the selected SSH agent asynchronously and emit `reply(id, true, {status})`.
        #[qinvokable]
        #[cxx_name = "probeSshAgent"]
        fn probe_ssh_agent(&self, id: &QString, mode: &QString, custom_path: &QString);
        #[qinvokable]
        #[cxx_name = "canInstallRex"]
        fn can_install_rex(&self) -> bool;
        #[qinvokable]
        #[cxx_name = "installRex"]
        fn install_rex(&self);
        #[qsignal]
        #[cxx_name = "rexInstallFinished"]
        fn rex_install_finished(self: Pin<&mut Workspace>, error: QString);
        /// Stop the local Rex server via `rex server stop`.
        #[qinvokable]
        #[cxx_name = "stopLocalServer"]
        fn stop_local_server(&self, id: &QString, endpoint: &QString);
        /// Settings > General > Remote Control.
        #[qinvokable]
        #[cxx_name = "setRemoteControl"]
        fn set_remote_control(&self, enabled: bool);
        /// Settings > Interface > Customize Panes > Autobalance splits.
        #[qinvokable]
        #[cxx_name = "setAutobalanceSplits"]
        fn set_autobalance_splits(&self, enabled: bool);
        /// Settings > Terminal > Shell > Startup command (local hosts only).
        #[qinvokable]
        #[cxx_name = "setStartupCommand"]
        fn set_startup_command(&self, command: &QString);
        #[qinvokable]
        #[cxx_name = "setSessionOptions"]
        fn set_session_options(&self, close_last: bool, undo_secs: i32, folder: &QString);
    }

    impl cxx_qt::Threading for Workspace {}
}

pub struct WorkspaceRust {
    status: QString,
    session_id: QString,
    host_label: QString,
    sessions_json: QString,
    view_json: QString,
    blocks_json: QString,
    host_key: QString,
    host_connection: QString,
    drops_json: QString,
    hosts_json: QString,
    launch_error: QString,
    launch_pending: bool,
    host_name: QString,
    default_tailscale_hostname: QString,
    ssh_answers: HashMap<String, mpsc::UnboundedSender<Option<String>>>,
    commands: Option<mpsc::UnboundedSender<Command>>,
}

impl Default for WorkspaceRust {
    fn default() -> Self {
        let host = system_hostname();
        let ts_host = default_tailscale_hostname(&host);
        Self {
            status: QString::default(),
            session_id: QString::default(),
            host_label: QString::default(),
            sessions_json: QString::default(),
            view_json: QString::default(),
            blocks_json: QString::default(),
            host_key: QString::default(),
            host_connection: QString::default(),
            drops_json: QString::from("[]"),
            hosts_json: QString::default(),
            launch_error: QString::default(),
            launch_pending: false,
            host_name: QString::from(&host),
            default_tailscale_hostname: QString::from(&ts_host),
            ssh_answers: HashMap::new(),
            commands: None,
        }
    }
}

pub(crate) fn system_hostname() -> String {
    for path in ["/proc/sys/kernel/hostname", "/etc/hostname"] {
        if let Ok(raw) = std::fs::read_to_string(path) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    String::new()
}

pub(crate) fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Sanitize a hostname into a Tailscale DNS label ending in `-rex` (at most 63 bytes).
pub(crate) fn default_tailscale_hostname(host: &str) -> String {
    let mut slug = String::new();
    let mut pending_dash = false;
    for c in host.trim().chars() {
        if c.is_ascii_alphanumeric() {
            if pending_dash && !slug.is_empty() {
                slug.push('-');
            }
            pending_dash = false;
            slug.push(c.to_ascii_lowercase());
        } else if c == '\'' || c == '\u{2019}' {
            // Drop apostrophes like "Ryan's" -> "ryans" (matching macOS/Tailscale).
        } else if !slug.is_empty() {
            pending_dash = true;
        }
    }
    if slug.is_empty() {
        return "rex".into();
    }
    if slug == "rex" || slug.ends_with("-rex") {
        let trimmed = slug.trim_matches('-');
        if trimmed.len() <= 63 {
            return trimmed.to_string();
        }
    }
    let prefix = slug.trim_end_matches('-');
    let max_prefix = 63 - 4; // room for "-rex"
    let prefix = if prefix.len() > max_prefix {
        prefix[..max_prefix].trim_end_matches('-')
    } else {
        prefix
    };
    if prefix.is_empty() {
        "rex".into()
    } else {
        format!("{prefix}-rex")
    }
}

/// The pane and connection visible when a local paste was requested.
#[derive(serde::Deserialize)]
struct PasteTarget {
    host: String,
    session: String,
    block: String,
    connection: String,
}

impl PasteTarget {
    fn parse(json: &QString) -> Option<Self> {
        if json.len() > 32 * 1024 { return None; }
        let target: Self = serde_json::from_str(&json.to_string()).ok()?;
        if [&target.host, &target.session, &target.block].iter().any(|id| id.is_empty() || id.len() > 1024)
            || target.connection.is_empty() || target.connection.len() > 128 { return None; }
        Some(target)
    }
}

enum Command {
    DropFiles(PasteTarget, Vec<String>),
    CancelDrop(String),
    UploadImage { token: String, target: PasteTarget, focus_revision: Option<u64>, name: String, data: QByteArray },
    Action(String, Value),
    FocusBlock(String),
    Claim(String),
    FocusWindow(String, String),
    SwitchSession { host: String, session: String, window: String },
    Key(String, Value),
    Write(String, String),
    /// Bytes for this block itself, whether or not it has focus (the
    /// wheel's cursor keys over a pager).
    WriteBlock(String, String),
    Paste(String, String),
    /// The user has used the window (Settings, an action, typing): a
    /// remembered session coming up late doesn't take over.
    Engaged,
    /// A paste from the keyboard: into the session's focused pane as Rex
    /// has it once earlier moves have landed (the block names the session).
    PasteTyped(String, String),
    BlockEvent(String, String, Value),
    Resize(String, i32, i32, i32, i32),
    Theme(Value),
    Call(String, Value),
    Request(String, String, Value),
    CallHost(String, String, Value),
    RequestHost(String, String, String, Value),
    ProbeHost(String, String),
    RetryHost(String),
    /// Open a link from a block's terminal.
    OpenLink(String, String),
    /// Answered (by dropping the sender) once every host has handled what
    /// came before it.
    Flush(std::sync::mpsc::Sender<()>),
    /// The app is quitting; close every connection.
    Quit,
}

pub(crate) struct LaunchCommand {
    pub argv: Vec<String>,
    pub cwd: Option<String>,
}

// Immutable after the QML window has chosen its startup destination.
static QUICK: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();
static LINK_LAUNCH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LAUNCH_COMMAND: Mutex<Option<LaunchCommand>> = Mutex::new(None);

/// Command passed after `-e` on the command line, run once when the local
/// Rex server connects.
pub fn set_launch_command(argv: Vec<String>, cwd: Option<String>) {
    *LAUNCH_COMMAND.lock().unwrap() = (!argv.is_empty()).then_some(LaunchCommand { argv, cwd });
}

impl qobject::Workspace {
    /// Start connecting. The client label goes in from the start, so even the
    /// first hello to each host carries it.
    pub fn start(mut self: Pin<&mut Self>, preferred_session: &QString, client_label: &QString, quick_host: &QString, linked: bool) {
        if self.rust().commands.is_some() {
            return;
        }
        let (tx, rx) = mpsc::unbounded_channel();
        self.as_mut().rust_mut().commands = Some(tx);
        self.as_mut().set_status(QString::from("connecting"));
        let qt = self.qt_thread();
        let preferred = preferred_session.to_string();
        if !quick_host.is_empty() {
            let _ = QUICK.set((quick_host.to_string(), preferred.clone()));
        }
        LINK_LAUNCH.store(linked, std::sync::atomic::Ordering::Relaxed);
        let label = client_label.to_string().trim().to_string();
        let launch = LAUNCH_COMMAND.lock().unwrap().take();
        self.as_mut().set_launch_pending(launch.is_some());
        let (stop, stopped) = oneshot::channel();
        let (done_tx, done) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("rex".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                    .expect("tokio runtime");
                runtime.block_on(async {
                    tokio::select! {
                        _ = hub::run(rx, qt, preferred, label, launch) => {}
                        _ = stopped => {}
                    }
                });
                // Waits for each worker to finish what it's running, so no
                // stream is inside a terminal callback once this returns.
                runtime.shutdown_timeout(Duration::from_millis(500));
                let _ = done_tx.send(());
            })
            .expect("spawn rex thread");
        let commands = self.rust().commands.clone().expect("commands");
        *RUNTIME.lock().unwrap() = Some(Runtime { commands, stop, done });
    }

    fn command(&self, cmd: Command) {
        if let Some(tx) = &self.rust().commands {
            let _ = tx.send(cmd);
        }
    }

    pub fn answer_ssh(self: Pin<&mut Self>, id: &QString, cancel: bool, answer: &QString) {
        if let Some(tx) = self.rust().ssh_answers.get(&id.to_string()) {
            let _ = tx.send((!cancel).then(|| answer.to_string()));
        }
    }

    pub fn run_action(self: Pin<&mut Self>, name: &QString, args_json: &QString) {
        let args = serde_json::from_str(&args_json.to_string()).unwrap_or(Value::Null);
        self.command(Command::Action(name.to_string(), args));
    }
    pub fn claim_block(self: Pin<&mut Self>, block_id: &QString) {
        self.command(Command::Claim(block_id.to_string()));
    }
    pub fn focus_block(self: Pin<&mut Self>, block_id: &QString) {
        self.command(Command::FocusBlock(block_id.to_string()));
    }
    pub fn switch_session(self: Pin<&mut Self>, host: &QString, session_id: &QString, window_id: &QString) {
        self.command(Command::SwitchSession {
            host: host.to_string(), session: session_id.to_string(), window: window_id.to_string(),
        });
    }
    pub fn send_key(self: Pin<&mut Self>, block_id: &QString, key_json: &QString) {
        if let Ok(key) = serde_json::from_str(&key_json.to_string()) {
            self.command(Command::Key(block_id.to_string(), key));
        }
    }
    pub fn write_text(self: Pin<&mut Self>, block_id: &QString, text: &QString) {
        self.command(Command::Write(block_id.to_string(), text.to_string()));
    }
    pub fn mark_engaged(self: Pin<&mut Self>) {
        self.command(Command::Engaged);
    }
    pub fn set_pane_area(self: Pin<&mut Self>, width: f64, height: f64) {
        *PANE_AREA.lock().unwrap() = (width, height);
    }
    pub fn write_to_block(self: Pin<&mut Self>, block_id: &QString, text: &QString) {
        self.command(Command::WriteBlock(block_id.to_string(), text.to_string()));
    }
    pub fn paste(self: Pin<&mut Self>, block_id: &QString, text: &QString) {
        self.command(Command::Paste(block_id.to_string(), text.to_string()));
    }
    pub fn upload_image(mut self: Pin<&mut Self>, token: &QString, target_json: &QString, focus_revision: &QString, name: &QString, data: &QByteArray) {
        let upload = || {
            if token.is_empty() || token.len() > 128 { return Err("Invalid image paste token."); }
            let target = PasteTarget::parse(target_json).ok_or(hub::TARGET_LOST)?;
            let focus_revision = if focus_revision.is_empty() { None } else {
                Some(focus_revision.to_string().parse().map_err(|_| hub::FOCUS_UNVERIFIED)?)
            };
            if !(1..=16 * 1024 * 1024).contains(&data.len()) { return Err("The image is empty or exceeds the 16 MiB upload limit."); }
            let cmd = Command::UploadImage { token: token.to_string(), target, focus_revision, name: name.to_string(), data: data.clone() };
            self.rust().commands.as_ref().ok_or(hub::TARGET_LOST)?.send(cmd).map_err(|_| hub::TARGET_LOST)
        };
        if let Err(message) = upload() {
            self.as_mut().image_paste_status(token.clone(), QString::from("error"), QString::from(message));
        }
    }
    pub fn drop_files(self: Pin<&mut Self>, target_json: &QString, paths_json: &QString) {
        if let Some(target) = PasteTarget::parse(target_json)
            && paths_json.len() <= 512 * 1024
            && let Ok(paths) = serde_json::from_str::<Vec<String>>(&paths_json.to_string())
            && (1..=64).contains(&paths.len())
        {
            self.command(Command::DropFiles(target, paths));
        } else {
            self.drop_notice(QString::from("Drop up to 64 local files or folders on a connected terminal."));
        }
    }
    pub fn cancel_drop(self: Pin<&mut Self>, id: &QString) {
        self.command(Command::CancelDrop(id.to_string()));
    }
    pub fn paste_typed(self: Pin<&mut Self>, block_id: &QString, text: &QString) {
        self.command(Command::PasteTyped(block_id.to_string(), text.to_string()));
    }
    pub fn block_event(self: Pin<&mut Self>, block_id: &QString, kind: &QString, payload_json: &QString) {
        let payload = serde_json::from_str(&payload_json.to_string()).unwrap_or(Value::Null);
        self.command(Command::BlockEvent(block_id.to_string(), kind.to_string(), payload));
    }
    pub fn resize_block(self: Pin<&mut Self>, block_id: &QString, cols: i32, rows: i32, cell_w: i32, cell_h: i32) {
        self.command(Command::Resize(block_id.to_string(), cols, rows, cell_w, cell_h));
    }
    pub fn set_terminal_theme(self: Pin<&mut Self>, theme_json: &QString) {
        if let Ok(theme) = serde_json::from_str(&theme_json.to_string()) {
            self.command(Command::Theme(theme));
        }
    }
    pub fn call(self: Pin<&mut Self>, method: &QString, params_json: &QString) {
        let params = serde_json::from_str(&params_json.to_string()).unwrap_or_else(|_| json!({}));
        self.command(Command::Call(method.to_string(), params));
    }
    pub fn request(self: Pin<&mut Self>, id: &QString, method: &QString, params_json: &QString) {
        let params = serde_json::from_str(&params_json.to_string()).unwrap_or_else(|_| json!({}));
        self.command(Command::Request(id.to_string(), method.to_string(), params));
    }
    pub fn call_host(self: Pin<&mut Self>, host: &QString, method: &QString, params_json: &QString) {
        let params = serde_json::from_str(&params_json.to_string()).unwrap_or_else(|_| json!({}));
        self.command(Command::CallHost(host.to_string(), method.to_string(), params));
    }
    pub fn request_host(self: Pin<&mut Self>, id: &QString, host: &QString, method: &QString, params_json: &QString) {
        let params = serde_json::from_str(&params_json.to_string()).unwrap_or_else(|_| json!({}));
        self.command(Command::RequestHost(id.to_string(), host.to_string(), method.to_string(), params));
    }
    pub fn probe_host(self: Pin<&mut Self>, id: &QString, address: &QString) {
        self.command(Command::ProbeHost(id.to_string(), address.to_string()));
    }
    pub fn retry_host(self: Pin<&mut Self>, host: &QString) {
        self.command(Command::RetryHost(host.to_string()));
    }
    pub fn open_link(self: Pin<&mut Self>, block_id: &QString, url: &QString) {
        self.command(Command::OpenLink(block_id.to_string(), url.to_string()));
    }
    pub fn address_looks_open(&self, address: &QString) -> bool {
        Endpoint::address_looks_open(&address.to_string())
    }
    pub fn guess_host_name(&self, address: &QString) -> QString {
        QString::from(&Endpoint::guess_name(&address.to_string()))
    }
    /// Render locally. An invitation must never go to an image service,
    /// a resource URL, or a disk cache.
    pub fn qr_modules(&self, text: &QString) -> QString {
        use qrcodegen::{QrCode, QrCodeEcc};
        let text = text.to_string();
        if text.is_empty() || text.len() > 2048 { return QString::default(); }
        let Ok(code) = QrCode::encode_text(&text, QrCodeEcc::Medium) else { return QString::default() };
        let mut modules = String::new();
        for y in 0..code.size() {
            for x in 0..code.size() {
                modules.push(if code.get_module(x, y) { '1' } else { '0' });
            }
        }
        QString::from(&modules)
    }
    pub fn clear_launch_error(self: Pin<&mut Self>) {
        self.set_launch_error(QString::default());
    }
    pub fn set_ssh_agent(&self, mode: &QString, custom_path: &QString) {
        rex_client::set_ssh_agent(&mode.to_string(), &custom_path.to_string());
    }
    pub fn probe_ssh_agent(&self, id: &QString, mode: &QString, custom_path: &QString) {
        let qt = self.qt_thread();
        let req_id = id.to_string();
        let mode = mode.to_string();
        let custom_path = custom_path.to_string();
        std::thread::spawn(move || {
            let status = rex_client::probe_ssh_agent(&mode, &custom_path);
            let body = json!({"status": status}).to_string();
            let _ = qt.queue(move |ws| {
                ws.reply(QString::from(&req_id), true, QString::from(&body));
            });
        });
    }
    pub fn can_install_rex(&self) -> bool {
        use std::os::unix::fs::PermissionsExt;
        [REX_INSTALLER, PKEXEC, "/usr/bin/omarchy-update-pacman-guard"].iter().all(|path| {
            std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
    }
    pub fn install_rex(&self) {
        // Only the local UI can request this. No server-provided paths or
        // arguments cross the privilege boundary. Polkit handles authentication.
        let qt = self.qt_thread();
        std::thread::spawn(move || {
            let result = std::process::Command::new(PKEXEC).args(["--disable-internal-agent", REX_INSTALLER]).status();
            let error = match result {
                Ok(status) if status.success() => "",
                Ok(status) if status.code() == Some(126) => "Installation cancelled.",
                Ok(status) if status.code() == Some(127) => "Couldn’t get administrator approval. Try again or use the installation guide.",
                _ => "Couldn’t install Rex. Run sudo /usr/lib/little-arms/install-rex in a terminal for details.",
            };
            let _ = qt.queue(move |ws| ws.rex_install_finished(QString::from(error)));
        });
    }
    pub fn stop_local_server(&self, id: &QString, endpoint: &QString) {
        let qt = self.qt_thread();
        let req_id = id.to_string();
        let endpoint = endpoint.to_string().trim().to_string();
        std::thread::spawn(move || {
            let mut cmd = std::process::Command::new(rex_client::local_rex_program());
            if !endpoint.is_empty() {
                cmd.args(["-S", &endpoint]);
            }
            let res = cmd.args(["server", "stop"]).output();
            let (ok, body) = match res {
                Ok(out) if out.status.success() => (true, json!({}).to_string()),
                Ok(out) => {
                    let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    let msg = if msg.is_empty() {
                        format!("rex server stop exited with {}", out.status)
                    } else {
                        msg
                    };
                    (false, json!({"error": msg}).to_string())
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    (false, json!({"error": "Rex server (rex) is not installed."}).to_string())
                }
                Err(e) => (false, json!({"error": format!("couldn't run rex server stop: {e}")}).to_string()),
            };
            let _ = qt.queue(move |ws| {
                ws.reply(QString::from(&req_id), ok, QString::from(&body));
            });
        });
    }
    pub fn set_remote_control(&self, enabled: bool) {
        hub::set_remote_control(enabled);
    }
    pub fn set_autobalance_splits(&self, enabled: bool) {
        AUTOBALANCE_SPLITS.store(enabled, std::sync::atomic::Ordering::SeqCst);
    }
    pub fn set_startup_command(&self, command: &QString) {
        let parsed = split_shell_command(&command.to_string());
        *STARTUP_COMMAND.lock().unwrap() = (!parsed.is_empty()).then_some(parsed);
    }
    pub fn set_session_options(&self, close_last: bool, undo_secs: i32, folder: &QString) {
        *SESSION_OPTIONS.lock().unwrap() = SessionOptions {
            close_last,
            undo_secs: undo_secs.clamp(0, 300) as u32,
            folder: folder.to_string(),
        };
    }
}

static AUTOBALANCE_SPLITS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static STARTUP_COMMAND: Mutex<Option<Vec<String>>> = Mutex::new(None);

struct SessionOptions {
    close_last: bool,
    undo_secs: u32,
    folder: String,
}

static SESSION_OPTIONS: Mutex<SessionOptions> =
    Mutex::new(SessionOptions { close_last: false, undo_secs: 60, folder: String::new() });

fn initial_shell(local: bool) -> Value {
    let folder = SESSION_OPTIONS.lock().unwrap().folder.clone();
    // Resolve the path on the selected server, never against this client's home.
    shell_block(local, (!folder.is_empty()).then_some(folder))
}

fn close_payload(mut payload: Value, server_revision: u32, seconds: u32) -> Value {
    if seconds > 0 {
        // Older servers silently ignore seconds. Newer ones accept seconds
        // even when we negotiated 23, and ignore the boolean at API 33+.
        if server_revision >= 33 {
            payload["undoable_for_secs"] = seconds.into();
        } else {
            payload["undoable"] = true.into();
        }
    }
    payload
}

/// A session can have detached blocks (e.g. a running transfer). Only
/// close the whole session if this operation would close every block in it.
fn closes_entire_session(list: &Value, window: &str, pane: Option<&str>) -> bool {
    list["blocks"].as_array().is_some_and(|blocks| {
        !blocks.is_empty() && blocks.iter().all(|b| {
            b["placement"] == "placed" && b["window_id"] == window
                && pane.is_none_or(|id| b["block_id"] == id)
        })
    })
}

fn transfer_destination<'a>(
    order: &'a [(String, String)], source: &str, action: &str, args: &Value,
) -> Option<&'a str> {
    if order.len() < 2 { return None; }
    let at = order.iter().position(|(id, _)| id == source)?;
    let dest = match action {
        "client.tab.move_to_next_session" => (at + 1) % order.len(),
        "client.tab.move_to_previous_session" => (at + order.len() - 1) % order.len(),
        "client.tab.move_to_session" => {
            let target = args["to_session_id"].as_str()?;
            order.iter().position(|(id, _)| id == target && id != source)?
        }
        _ => return None,
    };
    Some(&order[dest].0)
}

fn split_shell_command(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut quote: Option<char> = None;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some('\'') => {
                if c == '\'' {
                    quote = None;
                } else {
                    cur.push(c);
                }
            }
            Some('"') => {
                if c == '"' {
                    quote = None;
                } else if c == '\\' {
                    if let Some(&next) = chars.peek()
                        && matches!(next, '"' | '\\' | '$' | '`')
                    {
                        cur.push(chars.next().unwrap());
                    } else {
                        cur.push(c);
                    }
                } else {
                    cur.push(c);
                }
            }
            _ => {
                if c.is_whitespace() {
                    if in_word {
                        args.push(std::mem::take(&mut cur));
                        in_word = false;
                    }
                } else if c == '\'' || c == '"' {
                    quote = Some(c);
                    in_word = true;
                } else if c == '\\' {
                    if let Some(next) = chars.next() {
                        cur.push(next);
                        in_word = true;
                    }
                } else {
                    cur.push(c);
                    in_word = true;
                }
            }
        }
    }
    if in_word {
        args.push(cur);
    }
    args
}

pub(super) fn shell_block(local: bool, cwd: Option<String>) -> Value {
    let mut opts = serde_json::Map::new();
    if let Some(dir) = cwd {
        opts.insert("cwd".into(), json!(dir));
    }
    if local
        && let Some(argv) = STARTUP_COMMAND.lock().unwrap().clone()
        && !argv.is_empty()
    {
        opts.insert("shell".into(), json!("none"));
        opts.insert("command".into(), json!(argv));
    }
    if opts.is_empty() {
        json!({"block": {"flavor": SHELL}})
    } else {
        json!({"block": {"flavor": SHELL, "options": opts}})
    }
}

fn first_leaf_id(node: &Value) -> Option<String> {
    if let Some(id) = node["block_id"].as_str() {
        return Some(id.to_string());
    }
    let split = &node["split"];
    if !split.is_object() {
        return None;
    }
    first_leaf_id(&split["before"]).or_else(|| first_leaf_id(&split["after"]))
}

/// Count how many leaves a subtree contributes along `direction` ("horizontal"
/// or "vertical"). Splits in the same direction add; perpendicular splits count
/// as one slot along this axis.
fn axis_weight(node: &Value, direction: &str) -> usize {
    if node["block_id"].is_string() {
        return 1;
    }
    let split = &node["split"];
    if !split.is_object() {
        return 0;
    }
    if split["direction"].as_str() == Some(direction) {
        axis_weight(&split["before"], direction) + axis_weight(&split["after"], direction)
    } else {
        1
    }
}

// Client actions use session.new_split's fractional before (left/top)
// share. The CLI's `rex split --ratio PCT` goes directly to the server.
fn split_ratio(args: &Value) -> rex_client::Result<Option<f64>> {
    let Some(value) = args.get("ratio") else { return Ok(None) };
    match value.as_f64() {
        Some(ratio) if ratio > 0.0 && ratio < 1.0 => Ok(Some(ratio)),
        _ => Err(rex_client::Error::Protocol("ratio must be greater than 0 and less than 1".into())),
    }
}

struct SplitResize<'a> {
    split: &'a Value,
    direction: &'static str,
    before: String,
    after: String,
    ratio: f64,
}

impl SplitResize<'_> {
    fn payload(&self, session: &str) -> Value {
        json!({"session_id": session, "direction": self.direction, "before_block_id": self.before,
               "after_block_id": self.after, "ratio": self.ratio})
    }

    // A parent split may also need balancing. Only the new split, still
    // at the requested ratio, can trigger the notice.
    fn overrides(&self, id: Option<&str>, requested: Option<f64>) -> bool {
        id.is_some() && self.split["split_id"].as_str() == id
            && requested.is_some_and(|r| self.split["ratio"].as_f64().is_some_and(|v| (r - v).abs() < 1e-6))
    }
}

/// Compute `session.resize_pane` payloads that equalize every split in `layout`.
fn balanced_split_resizes(layout: &Value) -> Vec<SplitResize<'_>> {
    fn walk<'a>(node: &'a Value, out: &mut Vec<SplitResize<'a>>) {
        let split = &node["split"];
        if !split.is_object() {
            return;
        }
        let dir = match split["direction"].as_str() {
            Some("vertical") => "vertical",
            _ => "horizontal",
        };
        let before = &split["before"];
        let after = &split["after"];
        let w_before = axis_weight(before, dir);
        let w_after = axis_weight(after, dir);
        if w_before > 0
            && w_after > 0
            && let (Some(b_id), Some(a_id)) = (first_leaf_id(before), first_leaf_id(after))
        {
            let target = w_before as f64 / (w_before + w_after) as f64;
            let current = split["ratio"].as_f64().unwrap_or(0.5);
            if (current - target).abs() > 0.01 {
                out.push(SplitResize { split, direction: dir, before: b_id, after: a_id, ratio: target });
            }
        }
        walk(before, out);
        walk(after, out);
    }
    let mut out = Vec::new();
    walk(layout, &mut out);
    out
}

/// The running tokio runtime, for `shutdown`.
struct Runtime {
    commands: mpsc::UnboundedSender<Command>,
    stop: oneshot::Sender<()>,
    done: std::sync::mpsc::Receiver<()>,
}

static RUNTIME: Mutex<Option<Runtime>> = Mutex::new(None);
/// The pane area's size in cells (columns, rows), from QML, to estimate the
/// grid of a pane that hasn't reported its own yet.
static PANE_AREA: Mutex<(f64, f64)> = Mutex::new((0.0, 0.0));

/// Stop the Rex connections and wait (up to `timeout`) for every tokio
/// thread to go quiet. Call it after the event loop ends and before the QML
/// engine goes: stream tasks call into terminal cores and the notifier,
/// which die with the engine and the app.
pub fn shutdown(timeout: Duration) {
    let Some(runtime) = RUNTIME.lock().unwrap().take() else { return };
    // Let what the UI sent on its way out (held mouse buttons' releases)
    // reach each host's connection before it closes.
    let (flushed, done) = std::sync::mpsc::channel();
    if runtime.commands.send(Command::Flush(flushed)).is_ok() {
        let until = Instant::now() + Duration::from_millis(400);
        while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
            done.recv_timeout(until.saturating_duration_since(Instant::now()))
        {
            if Instant::now() >= until {
                break;
            }
        }
    }
    // Hang up properly first, so each server drops this client at once
    // rather than listing it as "connection lost". This doesn't go through
    // the host tasks, which may be waiting on a slow call.
    let _ = runtime.commands.send(Command::Quit);
    hub::hang_up_all(Duration::from_millis(600));
    let _ = runtime.stop.send(());
    if runtime.done.recv_timeout(timeout).is_err() {
        eprintln!("little-arms: network thread didn't stop in {timeout:?}");
    }
}

const SHELL: &str = "com.superlogical.terminal.shell";
const TERMINAL: &str = "com.superlogical.terminal";

/// What a host's state changed since the hub last published.
#[derive(Default)]
struct Dirty {
    view: bool,
    blocks: bool,
    sessions: bool,
}

/// What a host's task works through, one at a time: the hub's commands
/// and its own data streams reporting back.
enum HostInput {
    Hub(hub::HostCmd),
    SplitBalanced { session: String },
    /// A terminal stream ended, failed to open, or was refused.
    StreamEnded { block: String, connection: u64, stream: u64, healthy: bool },
    /// Time to try a failed stream again.
    RetryStream { block: String, connection: u64, retry: u64 },
    /// Blocks that left every session a moment ago, each with its mark;
    /// release any still gone since then.
    Vanished { blocks: Vec<(String, u64)> },
}

/// A block's open (or opening) data stream. Dropping it stops the stream.
struct Stream {
    id: u64,
    task: AbortHandle,
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Every block a host has opened a terminal stream for, shared between its
/// task and the hub. When the hub removes the host it marks this torn down,
/// so no new stream starts, and frees each block from it: the task's own
/// list, not the last thing it published, which can lag behind.
#[derive(Default)]
struct Opened {
    torn_down: bool,
    blocks: HashSet<String>,
}
type SharedOpened = Arc<Mutex<Opened>>;

/// One server's sessions: the local one or a remote host. Each host's
/// state lives in its own task (see `hub`), so a slow host only slows itself.
struct State {
    control: Control,
    /// Copies (OSC 52) from the focused pane waiting to reach the desktop
    /// clipboard: each the block and its clipboard_written payload.
    clipboard: Vec<(String, Value)>,
    endpoint: Endpoint,
    /// The local server, which makes a first session when it has none.
    local: bool,
    dirty: Dirty,
    /// The session being shown, when it's on this server.
    current: String,
    /// Every session, in server order.
    order: Vec<(String, String)>,
    /// The latest view of each attached session.
    views: HashMap<String, Value>,
    /// The sessions this connection is attached to.
    attached: HashSet<String>,
    blocks: HashMap<String, Value>,
    /// Terminal streams by block, for this connection.
    streams: HashMap<String, Stream>,
    /// Blocks that should have a stream, whether or not one is running right
    /// now: every block we've opened one for until the block goes. Retries
    /// and reconnects reopen from this, so a background tab whose stream
    /// dropped keeps streaming (and notifying).
    wanted: HashSet<String>,
    /// Blocks whose stream is waiting out a retry backoff.
    retry_pending: HashMap<String, u64>,
    next_retry: u64,
    /// Blocks that left every session, with the mark of that disappearance.
    vanishing: HashMap<String, u64>,
    next_vanish: u64,
    /// Failed attempts in a row per block, for backing off.
    retries: HashMap<String, u32>,
    next_stream: u64,
    /// Counts connections, so a stream of an old one can't touch the new one.
    connection: u64,
    /// The hub's view token (unlike this State, its count survives parking).
    connection_token: String,
    /// The blocks we own, each with the session that holds it. Another
    /// client can take one; `refresh_view` notices and drops it here.
    owned: HashMap<String, String>,
    /// This connection's client id, learned from our first claim.
    me: String,
    sizes: HashMap<String, (i32, i32, i32, i32)>,
    theme: Option<Value>,
    /// Every terminal block in any attached session, to notice ones that go.
    known: HashSet<String>,
    /// This host's task, for streams to report back to.
    inbox: mpsc::UnboundedSender<HostInput>,
    opened: SharedOpened,
}

fn window_of(view: &Value, window_id: &str) -> Option<Value> {
    view["windows"].as_array()?.iter().find(|w| w["window_id"] == window_id).cloned()
}

fn focused_block(view: &Value) -> Option<&str> {
    let active = view["active_window_id"].as_str()?;
    view["windows"].as_array()?.iter().find(|w| w["window_id"] == active)?["focused_block_id"].as_str()
}

/// A terminal block's working directory from its info: the shell's OSC 7
/// directory (a path, or a file:// URL naming one), else the foreground
/// program's.
fn working_dir(info: &Value) -> Option<String> {
    let pwd = info["pwd"].as_str().map(|p| match p.strip_prefix("file://") {
        // file://host/path: the path starts at the first slash after the host.
        Some(rest) => percent_decode(rest.find('/').map_or("", |i| &rest[i..])),
        None => p.to_string(),
    });
    pwd.filter(|p| p.starts_with('/'))
        .or_else(|| info["cwd"].as_str().filter(|c| c.starts_with('/')).map(str::to_string))
}

/// `%XX` escapes decoded, as in a file:// URL's path. Anything that isn't a
/// valid escape, or bytes that aren't UTF-8, are kept as they were.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// For a zoomed block, the fraction of its tab it fills when unzoomed
/// (width, height), from its layout rect. None when it isn't zoomed.
fn zoomed_share(view: &Value, block: &str) -> Option<(f64, f64)> {
    let (window, layer) = layer_of(view, block)?;
    let zoomed = window["zoomed_block_id"].as_str().or(window["tiled_zoomed_block_id"].as_str());
    if zoomed != Some(block) {
        return None;
    }
    fn find(node: &Value, block: &str) -> Option<(f64, f64)> {
        if node["block_id"] == block {
            return Some((node["rect"][2].as_f64()?, node["rect"][3].as_f64()?));
        }
        let split = &node["split"];
        if !split.is_object() {
            return None;
        }
        find(&split["before"], block).or_else(|| find(&split["after"], block))
    }
    find(&layer["layout"], block)
}

/// The window and layer that hold a block.
fn layer_of(view: &Value, block: &str) -> Option<(Value, Value)> {
    for window in view["windows"].as_array()? {
        for layer in window["layers"].as_array().into_iter().flatten() {
            if layer["blocks"].as_array().into_iter().flatten().any(|b| b["block_id"] == block) {
                return Some((window.clone(), layer.clone()));
            }
        }
    }
    None
}

/// The floating pane to dock when the tiled layout is about to empty: the
/// topmost one showing, else the most recently minimized.
fn floating_to_dock(window: &Value) -> Option<String> {
    let layers: Vec<&Value> =
        window["layers"].as_array().into_iter().flatten().filter(|l| l["kind"] != "tiled").collect();
    let pick = layers.iter().rev().find(|l| l["state"] != "minimized").or_else(|| layers.last())?;
    pick["blocks"].as_array()?.first()?["block_id"].as_str().map(str::to_string)
}

/// A block in the window's tiled layout to dock a floating pane beside.
fn tiled_anchor(window: &Value) -> Option<String> {
    let tiled = window["layers"].as_array()?.iter().find(|l| l["kind"] == "tiled")?;
    let blocks = tiled["blocks"].as_array()?;
    let focused = window["focused_block_id"].as_str();
    blocks
        .iter()
        .find(|b| b["block_id"].as_str() == focused)
        .or_else(|| blocks.last())
        .and_then(|b| b["block_id"].as_str())
        .map(str::to_string)
}

/// Rects of the blocks in a layout tree, as window fractions.
fn layout_rects(node: &Value, out: &mut Vec<(String, [f64; 4])>) {
    if let Some(id) = node["block_id"].as_str() {
        let r = |i: usize| node["rect"][i].as_f64().unwrap_or(0.0);
        out.push((id.to_string(), [r(0), r(1), r(2), r(3)]));
    } else if node["split"].is_object() {
        layout_rects(&node["split"]["before"], out);
        layout_rects(&node["split"]["after"], out);
    }
}

/// The block next to `block` in direction `dir` within its tiled layout.
fn neighbour(view: &Value, block: &str, dir: &str) -> Option<String> {
    let (_, layer) = layer_of(view, block)?;
    let mut rects = Vec::new();
    layout_rects(&layer["layout"], &mut rects);
    let (_, me) = rects.iter().find(|(id, _)| id == block)?.clone();
    let (cx, cy) = (me[0] + me[2] / 2.0, me[1] + me[3] / 2.0);
    rects
        .iter()
        .filter(|(id, _)| id != block)
        .filter(|(_, r)| match dir {
            "left" => r[0] + r[2] <= me[0] + 1e-6 && r[1] < me[1] + me[3] && r[1] + r[3] > me[1],
            "right" => r[0] >= me[0] + me[2] - 1e-6 && r[1] < me[1] + me[3] && r[1] + r[3] > me[1],
            "up" => r[1] + r[3] <= me[1] + 1e-6 && r[0] < me[0] + me[2] && r[0] + r[2] > me[0],
            _ => r[1] >= me[1] + me[3] - 1e-6 && r[0] < me[0] + me[2] && r[0] + r[2] > me[0],
        })
        .min_by(|(_, a), (_, b)| {
            let d = |r: &[f64; 4]| (r[0] + r[2] / 2.0 - cx).powi(2) + (r[1] + r[3] / 2.0 - cy).powi(2);
            d(a).partial_cmp(&d(b)).unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(id, _)| id.clone())
}

/// Open one terminal stream and feed it to the block's emulator until it
/// ends. Says whether it opened at all.
/// Every terminal stream gets a generation, newer ones higher, taken before
/// its task starts. A replaced stream's task can still be mid-call when the
/// new one begins; the core ignores anything from an older generation.
static STREAM_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Free a block's emulator. Streams for it that are still starting (their
/// generation is below the current one) can't bring it back.
fn release_terminal(block: &str) {
    terminal_ffi::release(block, STREAM_GENERATION.load(std::sync::atomic::Ordering::SeqCst));
}

async fn run_stream(
    control: &Control, endpoint: &Endpoint, session: &str, block: &str, generation: u64, connection_token: &str,
) -> bool {
    let reply = control
        .call(
            "data.connect",
            json!({"session_id": session, "block_id": block, "data_ref_id": "terminal",
                   "subprotocol": "rex.data.terminal.v1"}),
        )
        .await;
    let ticket = match reply {
        Ok(r) => r["ticket"].as_str().unwrap_or_default().to_string(),
        Err(e) => {
            eprintln!("little-arms: data.connect {block}: {e}");
            return false;
        }
    };
    let opened = tokio::time::timeout(rex_client::CALL_TIMEOUT, rex_client::open_terminal_stream(endpoint, &ticket)).await;
    match opened {
        Ok(Ok(mut stream)) => {
            let debug = std::env::var_os("LITTLE_ARMS_DEBUG").is_some();
            // Dropping State or rebinding can abort this task while it waits for bytes.
            struct EndStream<'a>(&'a str, u64);
            impl Drop for EndStream<'_> {
                fn drop(&mut self) {
                    terminal_ffi::ended(self.0, self.1);
                }
            }
            terminal_ffi::begin(block, generation, stream.nonce, connection_token);
            let _end = EndStream(block, generation);
            while let Some(chunk) = stream.chunks.recv().await {
                if debug {
                    eprintln!("little-arms: stream {block} +{} bytes", chunk.len());
                }
                terminal_ffi::feed(block, generation, &chunk);
            }
            true
        }
        Ok(Err(e)) => {
            eprintln!("little-arms: stream {block}: {e}");
            false
        }
        Err(_) => {
            eprintln!("little-arms: stream {block}: timed out opening");
            false
        }
    }
}

fn order_from(list: &Value) -> Vec<(String, String)> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            Some((s["session_id"].as_str()?.to_string(), s["label"].as_str().unwrap_or_default().to_string()))
        })
        .collect()
}

impl State {
    fn view(&self) -> &Value {
        self.views.get(&self.current).unwrap_or(&Value::Null)
    }


    /// A tiled pane's grid from its share of the layout and the pane area's
    /// size in cells, less its padding (about 3 columns) and header (about
    /// 4 rows at usual fonts).
    fn estimated_size(&self, session: &str, block: &str) -> Option<(i32, i32)> {
        let (_, layer) = layer_of(self.views.get(session)?, block)?;
        if layer["kind"].as_str().is_some_and(|k| k != "tiled") {
            return None;
        }
        let mut rects = Vec::new();
        layout_rects(&layer["layout"], &mut rects);
        let rect = rects.iter().find(|(id, _)| id == block)?.1;
        // The pane area in cells of the panes on screen (QML measures it
        // with their font and pixel snapping), so no pixel ratio comes in.
        let (w, h) = *PANE_AREA.lock().unwrap();
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        Some(((rect[2] * w) as i32 - 3, (rect[3] * h) as i32 - 4))
    }

    fn focused_block_in(&self, session: &str) -> Option<String> {
        focused_block(self.views.get(session)?).map(str::to_string)
    }

    /// The attached session that holds a tab, preferring the one on screen.
    fn session_of_window(&self, window: &str) -> Option<String> {
        if self.views.get(&self.current).is_some_and(|v| window_of(v, window).is_some()) {
            return Some(self.current.clone());
        }
        self.views.iter().find(|(_, v)| window_of(v, window).is_some()).map(|(id, _)| id.clone())
    }

    fn terminal_blocks(view: &Value) -> Vec<String> {
        view["windows"].as_array().into_iter().flatten().flat_map(Self::window_terminals).collect()
    }

    fn window_terminals(window: &Value) -> impl Iterator<Item = String> {
        window["layers"].as_array().into_iter().flatten()
            .flat_map(|layer| layer["blocks"].as_array().into_iter().flatten())
            .filter(|block| block["creator_name"] == TERMINAL)
            .filter_map(|block| block["block_id"].as_str().map(str::to_string))
    }

    async fn attach(&mut self, session: &str) -> rex_client::Result<()> {
        let attached = self.control.call("session.attach", json!({"session_id": session})).await?;
        let view = attached.get("view").cloned().unwrap_or(attached);
        let old = self.views.get(session).and_then(|v| v["revision"].as_u64());
        let updated = old.is_none_or(|old| view["revision"].as_u64().unwrap_or(0) >= old);
        if updated {
            self.views.insert(session.to_string(), view);
        }
        self.attached.insert(session.to_string());
        self.prune();
        if updated && session == self.current {
            self.show_current().await;
        }
        Ok(())
    }

    /// Attach sessions the bootstrap listed but didn't attach: one created
    /// between our session.list and session.bootstrap.
    pub(super) async fn attach_missing(&mut self) {
        let missing: Vec<String> =
            self.order.iter().map(|(id, _)| id.clone()).filter(|id| !self.attached.contains(id)).collect();
        for id in missing {
            let _ = self.attach(&id).await;
        }
        if !self.current.is_empty() {
            self.publish_sessions();
        }
    }

    /// The session that holds a block, if any attached one does.
    fn session_of(&self, block: &str) -> Option<String> {
        if self.views.get(&self.current).is_some_and(|v| layer_of(v, block).is_some()) {
            return Some(self.current.clone());
        }
        self.views.iter().find(|(_, v)| layer_of(v, block).is_some()).map(|(id, _)| id.clone())
    }

    /// Forget blocks that are gone from every session: stop their streams
    /// and free their emulators and scrollback.
    /// Notice terminal blocks that left every attached session. A block can
    /// vanish for a moment as it moves between sessions (the source session's
    /// view updates before the destination's), so it's released only if it's
    /// still gone a little later; meanwhile its stream keeps running.
    fn prune(&mut self) {
        let now: HashSet<String> = self.views.values().flat_map(Self::terminal_blocks).collect();
        // Each disappearance gets its own mark; one that comes back clears
        // it, so an older timer can't release it during a later absence.
        self.vanishing.retain(|b, _| !now.contains(b));
        let gone: Vec<(String, u64)> = self
            .known
            .difference(&now)
            .map(|b| {
                self.next_vanish += 1;
                (b.clone(), self.next_vanish)
            })
            .collect();
        for (block, mark) in &gone {
            self.vanishing.insert(block.clone(), *mark);
        }
        if !gone.is_empty() {
            let inbox = self.inbox.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let _ = inbox.send(HostInput::Vanished { blocks: gone });
            });
        }
        // A wanted block that turned up again, maybe in another session, gets
        // its stream back if it lost it on the way.
        let returned: Vec<String> = now
            .iter()
            .filter(|b| {
                self.wanted.contains(*b) && !self.streams.contains_key(*b) && !self.retry_pending.contains_key(*b)
            })
            .cloned()
            .collect();
        self.known = now;
        for block in returned {
            if let Some(session) = self.session_of(&block) {
                self.open_stream(session, block);
            }
        }
    }

    /// Release blocks that are still gone from every session, from the same
    /// disappearance the timer was set for. Reconnects don't matter: the
    /// marks outlive them.
    fn vanished(&mut self, blocks: Vec<(String, u64)>) {
        let still: Vec<String> = blocks
            .into_iter()
            .filter(|(b, mark)| self.vanishing.get(b) == Some(mark) && !self.known.contains(b))
            .map(|(b, _)| b)
            .collect();
        for gone in &still {
            self.vanishing.remove(gone);
        }
        for gone in still.iter() {
            self.streams.remove(gone);
            self.retries.remove(gone);
            self.owned.remove(gone);
            self.sizes.remove(gone);
            if self.blocks.remove(gone).is_some() {
                self.dirty.blocks = true;
            }
            if std::env::var_os("LITTLE_ARMS_DEBUG").is_some() {
                eprintln!("little-arms: released {gone}");
            }
            self.opened.lock().unwrap().blocks.remove(gone);
            self.wanted.remove(gone);
            // A retry still waiting must not keep a block that comes back
            // (an undone close) from opening its stream.
            self.retry_pending.remove(gone);
            release_terminal(gone);
        }
    }

    /// The session's view as Rex has it now. Asked on the control
    /// connection, so its answer comes after every request sent before it,
    /// focus moves included. Published like any view: the event for the
    /// same revision will be skipped as already seen.
    async fn fresh_view(&mut self, session: &str) {
        self.refresh_view(session).await;
    }

    async fn refresh_view(&mut self, session: &str) {
        if let Ok(view) = self.control.call("session.view", json!({"session_id": session})).await {
            let old = self.views.get(session).and_then(|v| v["revision"].as_u64());
            if old.is_none_or(|old| view["revision"].as_u64().unwrap_or(0) >= old) {
                self.views.insert(session.to_string(), view);
            }
        }
        self.note_owners(session);
        self.prune();
        if session == self.current {
            self.show_current().await;
        } else {
            self.lookup_titles(session).await;
            self.publish_sessions();
        }
    }

    async fn refresh_order(&mut self) {
        if let Ok(list) = self.control.call("session.list", json!({})).await {
            self.order = order_from(&list["sessions"]);
        }
        self.publish_sessions();
    }

    /// Fetch titles for a session's blocks we haven't seen yet, so the
    /// sidebar can name every tab.
    async fn lookup_titles(&mut self, session: &str) {
        let blocks = self.views.get(session).map(Self::terminal_blocks).unwrap_or_default();
        for block in blocks {
            if self.blocks.contains_key(&block) {
                continue;
            }
            let mut info = json!({"title": "", "program": ""});
            let args = json!({"session_id": session, "block_id": block, "args": {}});
            if let Ok(t) = self.control.call("com.superlogical.terminal.title", args.clone()).await {
                info["title"] = t["title"].clone();
            }
            if let Ok(p) = self.control.call("com.superlogical.terminal.process", args.clone()).await {
                info["program"] = p["foreground"]["name"].clone();
                info["cwd"] = p["foreground"]["cwd"].clone();
            }
            // The directory the shell reported (OSC 7) before we connected;
            // pwd_changed only brings later ones.
            if let Ok(p) = self.control.call("com.superlogical.terminal.pwd", args.clone()).await {
                info["pwd"] = p["pwd"].clone();
            }
            if let Ok(st) = self.control.call("com.superlogical.terminal.program_status", args).await {
                for record in st["records"].as_array().into_iter().flatten() {
                    let id = record["id"].as_str().unwrap_or_default().to_string();
                    info["statuses"][id] = record.clone();
                }
            }
            self.blocks.insert(block, info);
        }
    }

    /// Open streams for the shown session's terminals and publish everything.
    async fn show_current(&mut self) {
        let current = self.current.clone();
        for block in Self::terminal_blocks(self.view()) {
            // One waiting out its backoff reopens when the timer fires.
            if !self.streams.contains_key(&block) && !self.retry_pending.contains_key(&block) {
                self.open_stream(current.clone(), block);
            }
        }
        for (id, _) in self.order.clone() {
            self.lookup_titles(&id).await;
        }
        self.publish_view();
        self.publish_blocks();
        self.publish_sessions();
    }

    fn open_stream(&mut self, session: String, block: String) {
        if self.control.is_closed() {
            // Kept in `wanted`; the reconnect opens it.
            self.wanted.insert(block);
            return;
        }
        // Under the lock, so the hub's teardown sees either this stream (and
        // its generation below its floor) or a host that won't open more.
        let generation = {
            let mut opened = self.opened.lock().unwrap();
            if opened.torn_down {
                return;
            }
            opened.blocks.insert(block.clone());
            STREAM_GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        };
        self.wanted.insert(block.clone());
        let id = self.next_stream;
        self.next_stream += 1;
        let control = self.control.clone();
        let endpoint = self.endpoint.clone();
        let inbox = self.inbox.clone();
        let connection = self.connection;
        let connection_token = self.connection_token.clone();
        let key = block.clone();
        let task = tokio::spawn(async move {
            let started = Instant::now();
            let opened = run_stream(&control, &endpoint, &session, &block, generation, &connection_token).await;
            // One that ran a while was fine; retry it straight away.
            let healthy = opened && started.elapsed() >= Duration::from_secs(5);
            let _ = inbox.send(HostInput::StreamEnded { block, connection, stream: id, healthy });
        })
        .abort_handle();
        self.streams.insert(key, Stream { id, task });
    }

    /// A stream stopped. While its pane is still around, try again, backing
    /// off when it keeps failing.
    fn stream_ended(&mut self, block: String, connection: u64, stream: u64, healthy: bool) {
        if connection != self.connection || self.streams.get(&block).is_none_or(|s| s.id != stream) {
            return;
        }
        self.streams.remove(&block);
        // With the control connection gone, the reconnect reopens every
        // wanted stream; retrying now would only fail.
        if !self.known.contains(&block) || self.control.is_closed() {
            return;
        }
        // Each retry has its own id, so a timer only acts for the retry it
        // was set for.
        self.next_retry += 1;
        let retry = self.next_retry;
        self.retry_pending.insert(block.clone(), retry);
        let failures = if healthy { 0 } else { self.retries.get(&block).copied().unwrap_or(0) + 1 };
        self.retries.insert(block.clone(), failures);
        let delay = (Duration::from_millis(250) * 2u32.pow(failures.min(6))).min(Duration::from_secs(15));
        let inbox = self.inbox.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            let _ = inbox.send(HostInput::RetryStream { block, connection, retry });
        });
    }

    /// Reopen a block's stream, wherever its session is.
    fn retry_stream(&mut self, block: String, connection: u64, retry: u64) {
        // A timer from an older connection, or for an earlier retry, mustn't
        // clear this one's backoff.
        if connection != self.connection || self.retry_pending.get(&block) != Some(&retry) {
            return;
        }
        self.retry_pending.remove(&block);
        if connection != self.connection
            || self.streams.contains_key(&block)
            || !self.wanted.contains(&block)
            || self.control.is_closed()
        {
            return;
        }
        if let Some(session) = self.session_of(&block) {
            self.open_stream(session, block);
        }
    }

    async fn switch_to(&mut self, session: &str) -> rex_client::Result<()> {
        // Attached, not just seen: a view can arrive through a session event
        // without the attachment that block events and streams need.
        if !self.attached.contains(session) {
            self.attach(session).await?;
        }
        self.current = session.to_string();
        self.show_current().await;
        Ok(())
    }

    async fn handle_event(&mut self, event: Event) {
        match event.kind.as_str() {
            "session_created" => {
                if let Some(id) = event.payload["session"]["session_id"].as_str() {
                    if self.attached.contains(id) {
                        self.refresh_view(id).await;
                    } else {
                        let _ = self.attach(id).await;
                    }
                }
                self.refresh_order().await;
            }
            "session_destroyed" => {
                let id = event.payload["session_id"]
                    .as_str()
                    .or_else(|| event.payload["session"]["session_id"].as_str())
                    .unwrap_or_default()
                    .to_string();
                self.views.remove(&id);
                self.attached.remove(&id);
                self.prune();
                self.refresh_order().await;
                if id == self.current {
                    // The drop-down belongs to this session. Once it's gone,
                    // let its window close without taking over another shell.
                    if QUICK.get().is_some() {
                        self.current.clear();
                        self.publish_view();
                        return;
                    }
                    match self.order.first().map(|(id, _)| id.clone()) {
                        Some(next) => {
                            let _ = self.switch_to(&next).await;
                        }
                        // An immediately exiting startup command would otherwise
                        // create and destroy replacement sessions forever.
                        None if self.local && !SESSION_OPTIONS.lock().unwrap().close_last => {
                            let _ = self.new_session(None).await;
                        }
                        None => {
                            // The hub moves to a session on another host.
                            self.current.clear();
                            self.publish_view();
                        }
                    }
                }
            }
            "session_moved" => self.refresh_order().await,
            "session_event" => {
                let Some(session) = event.payload["session_id"].as_str().map(str::to_string) else { return };
                let inner = &event.payload["event"];
                match inner["type"].as_str().unwrap_or_default() {
                    "session_view_changed" => {
                        let revision = inner["payload"]["revision"].as_u64().unwrap_or(0);
                        let known = self.views.get(&session).and_then(|v| v["revision"].as_u64()).unwrap_or(0);
                        if revision > known {
                            self.refresh_view(&session).await;
                        }
                    }
                    "session_label_changed" => self.refresh_order().await,
                    "block_event" => {
                        let payload = &inner["payload"];
                        if payload["name"] == "child_exited" && payload["creator_name"] == TERMINAL {
                            self.close_after_exit(&session, payload).await;
                        } else {
                            self.handle_block_event(payload);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// An empty view alone could mean a transfer or an incomplete bootstrap.
    /// Require a real program exit in a terminal we were using and confirm
    /// the server has no remaining blocks, including detached ones.
    async fn close_after_exit(&mut self, session: &str, payload: &Value) {
        let Some(block) = payload["block_id"].as_str() else { return };
        if !SESSION_OPTIONS.lock().unwrap().close_last
            || !self.attached.contains(session)
            || (session != self.current && self.owned.get(block).is_none_or(|s| s != session))
            || self.views.get(session).and_then(|v| layer_of(v, block)).is_none()
        {
            return;
        }
        let args = json!({"session_id": session});
        if let Ok(list) = self.control.call("session.list_blocks", args.clone()).await
            && list["blocks"].as_array().is_some_and(Vec::is_empty)
            && SESSION_OPTIONS.lock().unwrap().close_last
        {
            self.control.send("session.destroy", args);
        }
    }

    fn handle_block_event(&mut self, payload: &Value) {
        let Some(block) = payload["block_id"].as_str() else { return };
        let name = payload["name"].as_str().unwrap_or_default();
        let name = name.rsplit('.').next().unwrap_or(name);
        let data = &payload["payload"];
        let entry = self.blocks.entry(block.to_string()).or_insert_with(|| json!({"title": "", "program": ""}));
        match name {
            "title_changed" => entry["title"] = data["title"].clone(),
            "process_changed" => {
                entry["program"] = data["foreground"]["name"].clone();
                entry["cwd"] = data["foreground"]["cwd"].clone();
            }
            "pwd_changed" => entry["pwd"] = data["pwd"].clone(),
            // A program copied (OSC 52). Only the pane you're working in may
            // set the desktop clipboard, as in Rex: one in a background tab
            // or another session can't overwrite what you copied.
            "clipboard_written" => {
                if !self.current.is_empty() && self.focused_block_in(&self.current).as_deref() == Some(block) {
                    self.clipboard.push((block.to_string(), data.clone()));
                }
                return;
            }
            "bell" => entry["bell"] = json!(true),
            // OSC 7501 program status, keyed by record id ("" for the root).
            "program_status_changed" => {
                let id = data["id"].as_str().unwrap_or_default().to_string();
                entry["statuses"][id] = data["record"].clone();
            }
            "program_status_removed" => {
                if let Some(statuses) = entry["statuses"].as_object_mut() {
                    for id in data["ids"].as_array().into_iter().flatten() {
                        statuses.remove(id.as_str().unwrap_or_default());
                    }
                }
            }
            _ => return,
        }
        self.publish_blocks();
    }

    async fn new_session(&mut self, label: Option<&str>) -> rex_client::Result<()> {
        let initial = initial_shell(self.local);
        let mut request = json!({"initial_windows": [{"layout": initial}]});
        if let Some(label) = label.filter(|l| !l.is_empty()) {
            request["label"] = label.into();
        }
        let created = self.control.call("session.create", request).await?;
        if let Some(id) = created["session_id"].as_str() {
            let id = id.to_string();
            self.attach(&id).await?;
            self.refresh_order().await;
            self.switch_to(&id).await?;
        }
        Ok(())
    }

    async fn handle_command(&mut self, cmd: Command) -> rex_client::Result<()> {
        // Input goes to the session that holds the block, which is the shown
        // one unless the block just moved.
        let session_of = |st: &State, block: &str| st.session_of(block).unwrap_or_else(|| st.current.clone());
        match cmd {
            Command::Action(name, args) => self.action(&name, args).await?,
            Command::Claim(block) => self.reclaim(&block).await,
            Command::FocusBlock(block) => {
                let s = session_of(self, &block);
                self.control.send("session.focus_block", json!({"session_id": s, "block_id": block}));
            }
            Command::FocusWindow(session, window) => {
                if !session.is_empty() && session != self.current {
                    self.switch_to(&session).await?;
                }
                self.control
                    .send("session.focus_window", json!({"session_id": self.current, "window_id": window}));
            }
            Command::Key(block, key) => {
                self.reclaim(&block).await;
                // To the session's focused pane as Rex has it when the key
                // arrives, not the pane named: a focus move sent just before
                // (a split, a directional move, a click) lands first, so the
                // key follows it instead of reaching the pane being left.
                let s = session_of(self, &block);
                self.control.send("client.key", json!({"session_id": s, "key": key}));
            }
            Command::WriteBlock(block, text) => {
                let s = session_of(self, &block);
                let key = json!({"key": "unidentified", "mods": "", "consumed_mods": "", "text": text,
                                 "unshifted_codepoint": 0, "composing": false, "action": "press"});
                self.control.send("client.key", json!({"session_id": s, "block_id": block, "key": key}));
            }
            Command::Write(block, text) => {
                self.reclaim(&block).await;
                // Committed input-method text goes down the same ordered path as
                // keys, so it can't overtake (or be overtaken by) typing.
                let s = session_of(self, &block);
                let key = json!({"key": "unidentified", "mods": "", "consumed_mods": "", "text": text,
                                 "unshifted_codepoint": 0, "composing": false, "action": "press"});
                self.control.send("client.key", json!({"session_id": s, "key": key}));
            }
            Command::PasteTyped(block, text) => {
                // block.event needs a block, so ask Rex which pane has focus
                // now: the question goes out behind any move sent before it.
                let s = session_of(self, &block);
                self.fresh_view(&s).await;
                let target = self.focused_block_in(&s).unwrap_or(block);
                self.reclaim(&target).await;
                self.control.send(
                    "block.event",
                    json!({"session_id": s, "block_id": target, "event": {"type": "paste", "payload": {"text": text}}}),
                );
            }
            Command::Paste(block, text) => {
                self.reclaim(&block).await;
                let s = session_of(self, &block);
                self.control.send(
                    "block.event",
                    json!({"session_id": s, "block_id": block, "event": {"type": "paste", "payload": {"text": text}}}),
                );
            }
            Command::BlockEvent(block, kind, payload) => {
                // Moving the pointer over a pane isn't using it, and neither
                // is focus coming and going (a pane closing as its session is
                // switched away); clicks, drags and the wheel are.
                let passive = kind == "focus"
                    || (kind == "mouse"
                        && payload["action"] == "motion"
                        && payload["buttons"].as_object().is_none_or(|b| b.is_empty()));
                // A pane already gone from every session (its session just
                // closed) has nobody to tell.
                let Some(s) = self.session_of(&block) else { return Ok(()) };
                if !passive {
                    self.reclaim(&block).await;
                }
                self.control.send(
                    "block.event",
                    json!({"session_id": s, "block_id": block, "event": {"type": kind, "payload": payload}}),
                );
            }
            Command::Resize(block, cols, rows, cw, ch) => {
                // A block we no longer own (after a reconnect) still needs
                // claiming, and its colors, even at the same size.
                if self.sizes.get(&block) == Some(&(cols, rows, cw, ch)) && self.owned.contains_key(&block) {
                    return Ok(());
                }
                self.sizes.insert(block.clone(), (cols, rows, cw, ch));
                self.own(&block, false).await;
                let s = session_of(self, &block);
                self.control.send(
                    "com.superlogical.terminal.resize",
                    json!({"session_id": s, "block_id": block,
                           "args": {"columns": cols, "rows": rows, "cell_width_px": cw, "cell_height_px": ch}}),
                );
            }
            Command::Call(method, params) => self.control.send(&method, params),
            // The hub answers these itself.
            Command::Engaged
            | Command::SwitchSession { .. }
            | Command::UploadImage { .. }
            | Command::DropFiles(..)
            | Command::CancelDrop(..)
            | Command::Request(..)
            | Command::CallHost(..)
            | Command::RequestHost(..)
            | Command::ProbeHost(..)
            | Command::RetryHost(..)
            | Command::OpenLink(..)
            | Command::Flush(..)
            | Command::Quit => {}
            Command::Theme(theme) => {
                self.theme = Some(theme.clone());
                // Every terminal we show, owned or waiting in line: Rex keeps
                // each client's wish, so the colors are right the moment one
                // passes to us. Each block names its own session; another
                // one gets "block not found" and leaves the old colors.
                let blocks: Vec<String> = self.sizes.keys().cloned().collect();
                for block in blocks {
                    let Some(session) = self.owned.get(&block).cloned().or_else(|| self.session_of(&block)) else {
                        continue;
                    };
                    self.control.send(
                        "com.superlogical.terminal.set_theme",
                        json!({"session_id": session, "block_id": block, "args": theme}),
                    );
                }
            }
        }
        Ok(())
    }

    /// Take a block back when we use it after another client took it, and
    /// give it our size again.
    async fn reclaim(&mut self, block: &str) {
        // A click can come before the pane's first size; take it anyway, and
        // the size follows when the pane reports one.
        if self.owned.contains_key(block) {
            return;
        }
        self.own(block, true).await;
        if let Some(&(cols, rows, cw, ch)) = self.sizes.get(block) {
            let s = self.session_of(block).unwrap_or_else(|| self.current.clone());
            self.control.send(
                "com.superlogical.terminal.resize",
                json!({"session_id": s, "block_id": block,
                       "args": {"columns": cols, "rows": rows, "cell_width_px": cw, "cell_height_px": ch}}),
            );
        }
    }

    /// Forget blocks another client now owns, so the next use takes them back.
    fn note_owners(&mut self, session: &str) {
        if self.me.is_empty() {
            return;
        }
        let Some(view) = self.views.get(session) else { return };
        let mut lost = Vec::new();
        for window in view["windows"].as_array().into_iter().flatten() {
            for layer in window["layers"].as_array().into_iter().flatten() {
                for b in layer["blocks"].as_array().into_iter().flatten() {
                    let (Some(id), Some(owner)) = (b["block_id"].as_str(), b["owner"].as_str()) else { continue };
                    if owner != self.me && self.owned.contains_key(id) {
                        lost.push(id.to_string());
                    }
                }
            }
        }
        for id in lost {
            self.owned.remove(&id);
        }
    }

    /// Claim a block so it takes its size and colors from us. `take` makes
    /// us the owner now (you typed or clicked in it); otherwise we only get
    /// in line, so merely showing a pane doesn't pull it away from another
    /// client someone is using.
    async fn own(&mut self, block: &str, take: bool) {
        if self.owned.contains_key(block) {
            return;
        }
        let session = self.session_of(block).unwrap_or_else(|| self.current.clone());
        let mode = if take { "take" } else { "request" };
        let Ok(result) = self
            .control
            .call("session.own_block", json!({"session_id": session, "block_ids": [block], "mode": mode}))
            .await
        else {
            return;
        };
        let owner = result["blocks"]
            .as_array()
            .and_then(|b| b.iter().find(|e| e["block_id"] == block))
            .and_then(|e| e["owner"].as_str())
            .unwrap_or_default()
            .to_string();
        if self.me.is_empty() && take {
            self.me = owner.clone();
        }
        // Our colors go in whether or not we own it yet, like our size.
        if let Some(theme) = &self.theme {
            self.control.send(
                "com.superlogical.terminal.set_theme",
                json!({"session_id": session, "block_id": block, "args": theme}),
            );
        }
        if owner.is_empty() || owner != self.me {
            return;
        }
        self.owned.insert(block.to_string(), session);
    }

    /// Actions `action` runs itself, for answering client.perform. Anything
    /// else it hands to the server as a config action, which a perform
    /// request mustn't do (the server could ask us again).
    fn runs_action(name: &str, args: &Value) -> bool {
        const ACTIONS: &[&str] = &[
            "client.close", "client.tab.close", "client.tab.goto", "client.tab.new", "client.tab.next",
            "client.tab.previous", "client.tab.rename", "client.undo_close", "pane.balance", "pane.close",
            "client.tab.move_to_session", "client.tab.move_to_previous_session", "client.tab.move_to_next_session",
            "pane.float", "pane.focus.down", "pane.focus.left", "pane.focus.right", "pane.focus.up",
            "pane.focus_next", "pane.focus_previous", "pane.minimize_all_floating", "pane.minimize_floating",
            "pane.move.down", "pane.move.left", "pane.move.right", "pane.move.up", "pane.new_floating",
            "pane.reset", "pane.split.auto", "pane.split.down", "pane.split.left", "pane.split.right",
            "pane.split.up", "pane.zoom", "session.close", "session.move_down", "session.move_up",
            "session.rename", "session.undo_close",
        ];
        let direction = args["direction"].as_str().unwrap_or_default();
        let name = match name {
            "pane.split" | "pane.focus" if !direction.is_empty() => format!("{name}.{direction}"),
            _ => name.to_string(),
        };
        ACTIONS.contains(&name.as_str())
    }

    /// Answer a client.perform: run the action, then reply with its result.
    async fn perform(&mut self, request: &Value) {
        let call_id = request["call_id"].clone();
        let name = request["action"].as_str().unwrap_or_default().to_string();
        let mut args = request.get("args").cloned().filter(Value::is_object).unwrap_or_else(|| json!({}));
        for key in ["session_id", "block_id"] {
            if args.get(key).is_none() && request[key].is_string() {
                args[key] = request[key].clone();
            }
        }
        let outcome = if Self::runs_action(&name, &args) {
            self.action(&name, args).await.map_err(|e| ("failed", e.to_string()))
        } else {
            Err(("not_supported", format!("Little Arms has no action {name}")))
        };
        let reply = match outcome {
            Ok(()) => json!({"call_id": call_id, "result": null}),
            Err((code, message)) => json!({"call_id": call_id, "error": {"code": code, "message": message}}),
        };
        self.control.send("client.reply", reply);
    }

    async fn transfer_tab(&mut self, name: &str, args: &Value, source: &str, window: &str) -> rex_client::Result<()> {
        // The order belongs to this one server. Never copy a tab to another
        // host by rebuilding it from the programs it happens to be showing.
        let to = transfer_destination(&self.order, source, name, args)
            .ok_or_else(|| rex_client::Error::Protocol("Choose a different session on this host.".into()))?
            .to_owned();
        if !self.attached.contains(&to) {
            self.attach(&to).await?;
        }
        self.control.call("session.transfer_window", json!({
            "session_id": source, "window_id": window, "to_session_id": to, "focus": true,
        })).await?;
        self.refresh_view(source).await;
        // The transferred blocks keep their IDs but the old session can no
        // longer open streams, claim them or send them input.
        self.refresh_view(&to).await;
        let moved = self.views.get(&to).and_then(|v| window_of(v, window))
            .iter().flat_map(Self::window_terminals).collect::<Vec<_>>();
        for block in &moved {
            self.streams.remove(block);
            self.owned.remove(block);
            self.retries.remove(block);
            self.retry_pending.remove(block);
        }
        self.switch_to(&to).await?;
        self.resync_sizes(moved).await;
        Ok(())
    }

    async fn action(&mut self, name: &str, args: Value) -> rex_client::Result<()> {
        // Menus name their own session, window or pane; keys and the palette
        // act on what's focused in the session being shown.
        // Arguments given with the wrong type are refused rather than
        // ignored, so a bad request can't fall back to acting on whatever is
        // focused.
        for key in ["session_id", "block_id", "window_id"] {
            if args.get(key).is_some_and(|v| !v.is_string()) {
                return Err(rex_client::Error::Protocol(format!("{key} must be a string")));
            }
        }
        if args.get("wrap").is_some_and(|v| !v.is_boolean()) {
            return Err(rex_client::Error::Protocol("wrap must be true or false".into()));
        }
        // Undo Close shows what came back, even when that's another
        // session (a closed session reopened).
        if name == "client.undo_close" || name == "session.undo_close" {
            let back = self.control.call("client.undo_close", json!({})).await?;
            if let Some(session) = back["session_id"].as_str().filter(|s| !s.is_empty() && *s != self.current) {
                let session = session.to_string();
                self.switch_to(&session).await?;
                if let Some(window) = back["window_id"].as_str() {
                    self.control.send("session.focus_window", json!({"session_id": session, "window_id": window}));
                }
            }
            return Ok(());
        }
        // A request that names a pane or tab but not its session acts in that
        // pane's or tab's session, not the one on screen.
        let s = args["session_id"]
            .as_str()
            .map(str::to_string)
            .or_else(|| args["block_id"].as_str().and_then(|b| self.session_of(b)))
            .or_else(|| args["window_id"].as_str().and_then(|w| self.session_of_window(w)))
            .unwrap_or_else(|| self.current.clone());
        // The pane the request names: its block, else the focused pane of the
        // tab it names. A pane action on a named tab acts in that tab, never
        // in whichever tab happens to be active.
        let named = match (args["block_id"].as_str(), args["window_id"].as_str()) {
            (Some(b), _) => Some(b.to_string()),
            (None, Some(w)) => self.views.get(&s).and_then(|v| window_of(v, w)).and_then(|w| {
                w["focused_block_id"].as_str().map(str::to_string)
            }),
            (None, None) => None,
        };
        // Splits, new tabs and other pane actions use the focus after each
        // earlier move has landed (two quick shortcuts in a row, or a click
        // then a shortcut), so ask Rex rather than trust the last view.
        // Directional moves are relative to Rex's own focus already.
        let transfer = matches!(name, "client.tab.move_to_session" | "client.tab.move_to_previous_session" | "client.tab.move_to_next_session");
        if !args["window_id"].is_string()
            && !args["block_id"].is_string()
            && ((name.starts_with("pane.") && !name.starts_with("pane.focus"))
                || matches!(name, "client.close" | "client.tab.new" | "client.tab.close") || transfer)
        {
            self.fresh_view(&s).await;
        }
        // The focused pane of the session the action names, which may not be
        // the one on screen (a `rex do` for another session).
        let focused =
            if args["window_id"].is_string() || args["block_id"].is_string() { named.clone() } else { self.focused_block_in(&s) };
        // A named pane has to exist, and its window is the one window-scoped
        // actions act on, so a stale id can't fall back to whatever is on
        // screen.
        if let Some(block) = args["block_id"].as_str()
            && self.views.get(&s).and_then(|v| layer_of(v, block)).is_none()
        {
            return Err(rex_client::Error::Protocol(format!("there's no pane {block}")));
        }
        let block_window = args["block_id"]
            .as_str()
            .and_then(|b| self.views.get(&s).and_then(|v| layer_of(v, b)))
            .and_then(|(w, _)| w["window_id"].as_str().map(str::to_string));
        // A named tab has to exist too.
        if let Some(w) = args["window_id"].as_str()
            && self.views.get(&s).and_then(|v| window_of(v, w)).is_none()
        {
            return Err(rex_client::Error::Protocol(format!("there's no tab {w}")));
        }
        if let (Some(w), Some(bw)) = (args["window_id"].as_str(), block_window.as_deref())
            && w != bw
        {
            return Err(rex_client::Error::Protocol(format!("pane {} isn't in tab {w}", args["block_id"])));
        }
        // Actions on a pane need one; a tab with nothing focused in it gets a
        // refusal, not a request that does nothing.
        const ON_PANE: [&str; 6] = ["pane.close", "pane.close_others", "client.close", "pane.zoom", "pane.float", "pane.reset"];
        if focused.is_none() && (ON_PANE.contains(&name) || name.starts_with("pane.split")) {
            return Err(rex_client::Error::Protocol(format!("{name}: there's no pane to act on")));
        }
        let active_window = args["window_id"]
            .as_str()
            .map(str::to_string)
            .or(block_window)
            .or_else(|| self.views.get(&s).and_then(|v| v["active_window_id"].as_str().map(str::to_string)));
        if transfer {
            let window = active_window.as_deref().ok_or_else(|| rex_client::Error::Protocol("No tab to move.".into()))?;
            return self.transfer_tab(name, &args, &s, window).await;
        }
        let (close_last, undo_secs) = {
            let prefs = SESSION_OPTIONS.lock().unwrap();
            (prefs.close_last, prefs.undo_secs)
        };
        let undo = |payload| close_payload(payload, self.control.server_revision(), undo_secs);
        // Destroying an empty session after closing the last tab would
        // discard its undo record. Close it as one undoable operation.
        if close_last && matches!(name, "client.tab.close" | "pane.close" | "client.close")
            && let Some(window) = active_window.as_deref()
            && self.views.get(&s).and_then(|v| v["windows"].as_array()).is_some_and(|ws| ws.len() == 1)
        {
            let pane = if name == "client.tab.close" { None } else { focused.as_deref() };
            let params = json!({"session_id": s});
            if let Ok(list) = self.control.call("session.list_blocks", params.clone()).await
                && closes_entire_session(&list, window, pane)
            {
                self.control.call("session.destroy", undo(params)).await?;
                return Ok(());
            }
        }
        let acted_layer = focused
            .as_deref()
            .and_then(|b| self.views.get(&s).and_then(|v| layer_of(v, b)))
            .map(|(_, l)| (l["layer_id"].as_str().map(str::to_string), l["kind"] == "tiled"));
        let new_block = shell_block(self.local, None);
        // A split or new tab starts where the focused pane is: the directory
        // its shell last reported (OSC 7), else its foreground program's.
        let pane_cwd = focused.as_deref().and_then(|b| self.blocks.get(b)).and_then(working_dir);
        let block_here = shell_block(self.local, pane_cwd);
        let requested = if name.starts_with("pane.split") { split_ratio(&args)? } else { None };
        let split = |direction: &str, side: &str| {
            let mut payload = json!({"session_id": s, "anchor_id": focused, "direction": direction, "side": side,
                                    "layout": block_here, "focus": true});
            if let Some(ratio) = requested {
                payload["ratio"] = ratio.into();
            }
            payload
        };
        let direction = args["direction"].as_str().unwrap_or_default().to_string();
        let name = match (name, direction.as_str()) {
            ("pane.split", d) if !d.is_empty() => format!("pane.split.{d}"),
            ("pane.focus", d) if !d.is_empty() => format!("pane.focus.{d}"),
            _ => name.to_string(),
        };
        // Every request goes out in order now; the action finishes when the
        // server has answered them all, so a caller (client.perform) hears
        // about a refusal instead of a false success.
        let c = self.control.clone();
        let mut ops: Vec<std::pin::Pin<Box<dyn std::future::Future<Output = rex_client::Result<Value>> + Send>>> = Vec::new();
        let mut send = |method: &str, payload: Value| ops.push(Box::pin(c.start(method, payload)));
        // Set when the action's target doesn't exist, so a caller hears so
        // instead of a success that did nothing.
        let mut missing: Option<String> = None;
        // A split leaves each half at least this many cells, so repeated
        // splits can't shrink a pane past reading (12 columns, 4 rows). The
        // new pane brings its own padding and gap (about 3 columns), and
        // going down its own header too (about 4 rows at usual fonts).
        // A pane that hasn't reported its grid yet (one just split off) is
        // estimated from its place in the layout.
        // A report from before the layout last changed (a split just
        // made) can be too big, so the smaller of the two counts.
        let size = focused.as_deref().and_then(|b| {
            let reported = self.sizes.get(b).map(|&(cols, rows, _, _)| {
                // A zoomed pane shows the whole tab, but Rex unzooms it to
                // split its own space: size it by its share of the tab.
                match zoomed_share(&self.views.get(&s).cloned().unwrap_or(Value::Null), b) {
                    Some((w, h)) => ((cols as f64 * w) as i32, (rows as f64 * h) as i32),
                    None => (cols, rows),
                }
            });
            match (reported, self.estimated_size(&s, b)) {
                (Some(r), Some(e)) => Some((r.0.min(e.0), r.1.min(e.1))),
                (r, e) => r.or(e),
            }
        });
        let auto_across = size.is_none_or(|(cols, rows)| cols >= rows.saturating_mul(2));
        if name.starts_with("pane.split")
            && let Some((cols, rows)) = size
        {
            let across = match name.as_str() {
                "pane.split.right" | "pane.split.left" => true,
                "pane.split.auto" => auto_across,
                _ => false,
            };
            let ratio = requested.unwrap_or(0.5);
            let smaller = ratio.min(1.0 - ratio);
            let (available, minimum) = if across { (f64::from(cols) - 3.0, 12.0) } else { (f64::from(rows) - 4.0, 4.0) };
            if available * smaller + 1e-9 < minimum {
                return Err(rex_client::Error::Protocol(format!(
                    "the pane is too {} to split ({cols}x{rows})",
                    if across { "narrow" } else { "short" }
                )));
            }
        }
        match name.as_str() {
            "client.tab.new" => send("session.new_window", json!({"session_id": s, "layout": block_here, "focus": true})),
            "pane.split.right" => send("session.new_split", split("horizontal", "after")),
            "pane.split.auto" => {
                let dir = if auto_across { "horizontal" } else { "vertical" };
                send("session.new_split", split(dir, "after"));
            }
            "pane.split.left" => send("session.new_split", split("horizontal", "before")),
            "pane.split.down" => send("session.new_split", split("vertical", "after")),
            "pane.split.up" => send("session.new_split", split("vertical", "before")),
            "pane.close_others" => {
                if let Some(keep) = focused.as_deref()
                    && let Some((_, layer)) = self.views.get(&s).and_then(|v| layer_of(v, keep))
                    && let Some(blocks) = layer["blocks"].as_array()
                {
                    for b in blocks {
                        if let Some(id) = b["block_id"].as_str()
                            && id != keep
                        {
                            send("block.close", undo(json!({"session_id": s, "block_id": id})));
                        }
                    }
                }
            }
            "pane.close" | "client.close" => {
                if let Some(block) = focused {
                    // Closing the tab's last tiled pane would leave its
                    // floating panes with nothing to dock beside, for good:
                    // Rex docks only next to a tiled block. Dock the topmost
                    // floating pane into its place first.
                    let view = self.views.get(&s).cloned().unwrap_or(Value::Null);
                    if let Some((window, layer)) = layer_of(&view, &block)
                        && layer["kind"] == "tiled"
                        && layer["blocks"].as_array().map_or(0, Vec::len) == 1
                        && let Some(dock) = floating_to_dock(&window)
                    {
                        send("session.move_block", json!({"session_id": s, "block_id": dock, "anchor_block_id": block,
                               "direction": "horizontal", "side": "after"}));
                    }
                    send("block.close", undo(json!({"session_id": s, "block_id": block})));
                }
            }
            "pane.zoom" => send("session.zoom_block", json!({"session_id": s, "block_id": focused})),
            "pane.float" => {
                // Float a tiled pane, or put a floating one back into the layout.
                let view = self.views.get(&s).cloned().unwrap_or(Value::Null);
                match focused.as_deref().and_then(|b| layer_of(&view, b)) {
                    Some((window, layer)) if layer["kind"] != "tiled" => match tiled_anchor(&window) {
                        Some(anchor) => send("session.move_block", json!({"session_id": s, "block_id": focused,
                               "anchor_block_id": anchor, "direction": "horizontal", "side": "after"})),
                        // Rex can only dock beside another block (move_block
                        // needs an anchor), so an empty layout stays empty.
                        None => eprintln!("little-arms: pane.float: the tab has no tiled pane to dock beside"),
                    },
                    // Floating the only tiled pane would strand it: nothing
                    // could put it back.
                    Some((_, layer)) if layer["blocks"].as_array().map_or(0, Vec::len) <= 1 => {
                        eprintln!("little-arms: pane.float: not floating the tab's only tiled pane");
                    }
                    _ => send(
                        "session.float_block",
                        json!({"session_id": s, "block_id": focused, "bounds": [0.2, 0.15, 0.6, 0.6]}),
                    ),
                }
            }
            "pane.new_floating" => send(
                "session.new_layer",
                json!({"session_id": s, "window_id": active_window, "bounds": [0.2, 0.15, 0.6, 0.6],
                       "layout": new_block, "focus": true}),
            ),
            "pane.minimize_floating" => {
                // Minimize the focused floating pane, or bring back the most
                // recently minimized one when nothing floating has focus.
                let view = self.views.get(&s).cloned().unwrap_or(Value::Null);
                match focused.as_deref().and_then(|b| layer_of(&view, b)) {
                    Some((_, layer)) if layer["kind"] != "tiled" && layer["state"] != "minimized" => send(
                        "session.set_layer_state",
                        json!({"session_id": s, "layer_id": layer["layer_id"], "state": "minimized"}),
                    ),
                    _ => {
                        let window = active_window.as_deref().and_then(|w| window_of(&view, w));
                        let minimized = window
                            .as_ref()
                            .and_then(|w| w["layers"].as_array().cloned())
                            .unwrap_or_default()
                            .into_iter()
                            .rev()
                            .find(|l| l["state"] == "minimized");
                        if let Some(layer) = minimized {
                            send("session.set_layer_state", json!({"session_id": s, "layer_id": layer["layer_id"],
                                   "state": "normal", "focus": true}));
                        }
                    }
                }
            }
            "pane.minimize_all_floating" => {
                // Minimize every floating pane in the tab, or restore them all
                // when they're all minimized already.
                let view = self.views.get(&s).cloned().unwrap_or(Value::Null);
                let layers: Vec<Value> = active_window
                    .as_deref()
                    .and_then(|w| window_of(&view, w))
                    .and_then(|w| w["layers"].as_array().cloned())
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|l| l["kind"] != "tiled")
                    .collect();
                let all_minimized = layers.iter().all(|l| l["state"] == "minimized");
                let state = if all_minimized { "normal" } else { "minimized" };
                for layer in layers {
                    send("session.set_layer_state",
                           json!({"session_id": s, "layer_id": layer["layer_id"], "state": state}));
                }
            }
            "pane.move.left" | "pane.move.right" | "pane.move.up" | "pane.move.down" => {
                // Swap with the neighbour in that direction, like Rex.
                let dir = name.rsplit('.').next().unwrap_or("right").to_string();
                let view = self.views.get(&s).cloned().unwrap_or(Value::Null);
                if let Some(block) = focused.as_deref()
                    && let Some(other) = neighbour(&view, block, &dir)
                {
                    send("session.swap_blocks", json!({"session_id": s, "block_id": block, "other_block_id": other}));
                }
            }
            // A request naming a pane starts from that pane: focus it first,
            // in the same ordered batch, then move.
            // Waits for that focus, so a pane Rex refuses can't let the move
            // go ahead from wherever focus was.
            "pane.focus.left" | "pane.focus.right" | "pane.focus.up" | "pane.focus.down" => {
                if let Some(block) = &named {
                    c.call("session.focus_block", json!({"session_id": s, "block_id": block})).await?;
                }
                let dir = name.rsplit('.').next().unwrap_or("right");
                let wrap = args["wrap"].as_bool().unwrap_or(false);
                send("session.focus_direction", json!({"session_id": s, "direction": dir, "wrap": wrap}));
            }
            "pane.focus_next" | "pane.focus_previous" => {
                if let Some(block) = &named {
                    c.call("session.focus_block", json!({"session_id": s, "block_id": block})).await?;
                }
                let method = if name == "pane.focus_next" { "session.focus_next_pane" } else { "session.focus_previous_pane" };
                let wrap = args["wrap"].as_bool().unwrap_or(true);
                send(method, json!({"session_id": s, "wrap": wrap}));
            }
            "pane.reset" => {
                if let Some(block) = focused {
                    send("com.superlogical.terminal.reset", json!({"session_id": s, "block_id": block, "args": {}}));
                }
            }
            "pane.balance" => {
                if let Some(view) = self.views.get(&s) {
                    let target_layer = focused
                        .as_deref()
                        .and_then(|b| layer_of(view, b).map(|(_, l)| l))
                        .or_else(|| {
                            active_window
                                .as_deref()
                                .and_then(|w| window_of(view, w))
                                .and_then(|win| {
                                    win["layers"].as_array().and_then(|ls| ls.iter().find(|l| l["kind"] == "tiled")).cloned()
                                })
                        });
                    if let Some(layer) = target_layer {
                        for resize in balanced_split_resizes(&layer["layout"]) {
                            send("session.resize_pane", resize.payload(&s));
                        }
                    }
                }
            }
            // From the named pane's or tab's tab when there is one, else the
            // server moves from the active tab.
            "client.tab.next" | "client.tab.previous" => match (args["block_id"].is_string()
                || args["window_id"].is_string())
            .then(|| active_window.clone())
            .flatten()
            {
                Some(from) => {
                    let windows = self.views.get(&s).and_then(|v| v["windows"].as_array().cloned()).unwrap_or_default();
                    if let Some(pos) = windows.iter().position(|w| w["window_id"] == from.as_str()) {
                        let n = windows.len();
                        let next = if name == "client.tab.next" { (pos + 1) % n } else { (pos + n - 1) % n };
                        send("session.focus_window", json!({"session_id": s, "window_id": windows[next]["window_id"]}));
                    }
                }
                None => {
                    let method =
                        if name == "client.tab.next" { "session.focus_next_window" } else { "session.focus_previous_window" };
                    send(method, json!({"session_id": s, "wrap": true}));
                }
            },
            "client.tab.goto" => {
                let windows = self.views.get(&s).and_then(|v| v["windows"].as_array().cloned()).unwrap_or_default();
                // An index given must be a whole number from 1 (or negative for
                // the last tab); one left out means the first.
                let index = match args.get("index") {
                    None => 1,
                    Some(v) => match v.as_i64() {
                        Some(i) if i != 0 => i,
                        _ => return Err(rex_client::Error::Protocol(format!("tab index {v} isn't a tab number"))),
                    },
                };
                // Like Rex: the ninth binding (or a negative index) goes to the last tab.
                let pick = if index < 0 || index == 9 {
                    windows.last()
                } else {
                    windows.get((index.max(1) - 1) as usize)
                };
                match pick {
                    Some(w) => send("session.focus_window", json!({"session_id": s, "window_id": w["window_id"]})),
                    None => missing = Some(format!("there's no tab {index}")),
                }
            }
            "client.tab.close" => {
                if let Some(ref w) = active_window {
                    send("session.close_window", undo(json!({"session_id": s, "window_id": w})));
                }
            }
            "client.tab.close_others" => {
                if let Some(ref keep) = active_window {
                    let windows = self.views.get(&s).and_then(|v| v["windows"].as_array().cloned()).unwrap_or_default();
                    for w in windows {
                        if let Some(id) = w["window_id"].as_str()
                            && id != keep.as_str()
                        {
                            send("session.close_window", undo(json!({"session_id": s, "window_id": id})));
                        }
                    }
                }
            }
            "client.tab.move.backward" | "client.tab.move.forward" => {
                if let Some(ref w) = active_window {
                    let windows = self.views.get(&s).and_then(|v| v["windows"].as_array().cloned()).unwrap_or_default();
                    let ids: Vec<&str> = windows.iter().filter_map(|x| x["window_id"].as_str()).collect();
                    if let Some(pos) = ids.iter().position(|id| *id == w.as_str()) {
                        let before = if name == "client.tab.move.backward" {
                            pos.checked_sub(1).map(|p| Value::from(ids[p]))
                        } else if pos + 2 < ids.len() {
                            Some(Value::from(ids[pos + 2]))
                        } else if pos + 1 < ids.len() {
                            Some(Value::Null)
                        } else {
                            None
                        };
                        if let Some(before) = before {
                            let mut payload = json!({"session_id": s, "window_id": w});
                            if !before.is_null() {
                                payload["before_window_id"] = before;
                            }
                            send("session.move_window", payload);
                        }
                    }
                }
            }
            "client.tab.rename" => {
                let Some(label) = args["label"].as_str() else {
                    return Err(rex_client::Error::Protocol("client.tab.rename needs a label".into()));
                };
                if let Some(ref w) = active_window {
                    send("session.set_window_label", json!({"session_id": s, "window_id": w, "label": label}));
                }
            }
            "client.undo_close" | "session.undo_close" => send("client.undo_close", json!({})),
            "session.refresh" => {
                self.refresh_order().await;
                self.refresh_view(&s).await;
            }
            "session.new" => {
                let label = args["label"].as_str().map(str::to_string);
                self.new_session(label.as_deref()).await?
            }
            "session.close" => send("session.destroy", undo(json!({"session_id": s}))),
            "session.rename" => {
                if let Some(label) = args["label"].as_str() {
                    send("session.set_label", json!({"session_id": s, "label": label}));
                }
            }
            "session.move_up" | "session.move_down" => {
                let ids: Vec<String> = self.order.iter().map(|(id, _)| id.clone()).collect();
                if let Some(pos) = ids.iter().position(|id| *id == s) {
                    let before = if name == "session.move_up" {
                        pos.checked_sub(1).map(|p| Value::from(ids[p].clone()))
                    } else if pos + 2 < ids.len() {
                        Some(Value::from(ids[pos + 2].clone()))
                    } else if pos + 1 < ids.len() {
                        Some(Value::Null)
                    } else {
                        None
                    };
                    if let Some(before) = before {
                        send("session.move", json!({"session_id": s, "before_session_id": before}));
                    }
                }
            }
            "session.next" | "session.previous" => {
                let ids: Vec<String> = self.order.iter().map(|(id, _)| id.clone()).collect();
                if let Some(pos) = ids.iter().position(|id| *id == self.current) {
                    let n = ids.len();
                    let next = if name == "session.next" { (pos + 1) % n } else { (pos + n - 1) % n };
                    if next != pos {
                        let id = ids[next].clone();
                        self.switch_to(&id).await?;
                    }
                }
            }
            _ => {
                // Anything else may be a config action from init.lua.
                send(
                    "client.action",
                    json!({"action": name, "args": args, "origin": "palette", "session_id": s, "block_id": focused}),
                );
            }
        }
        drop(send);
        // Every request already went out, so wait for all of them before
        // answering, and report the first that failed.
        // Awaited together, so their timeouts run side by side rather than
        // adding up; the first in request order that failed is reported.
        let mut failed = None;
        let mut created_split = None;
        let waiting: Vec<_> = ops.into_iter().map(tokio::spawn).collect();
        for task in waiting {
            match task.await {
                Ok(Err(e)) => {
                    failed.get_or_insert(e);
                }
                Err(_) => {
                    failed.get_or_insert(rex_client::Error::Closed);
                }
                Ok(Ok(reply)) if requested.is_some() => {
                    created_split = reply["split_ids"][0].as_str().map(str::to_owned);
                }
                Ok(Ok(_)) => {}
            }
        }
        if let Some(e) = failed {
            return Err(e);
        }
        if let Some(what) = missing {
            return Err(rex_client::Error::Protocol(what));
        }
        if AUTOBALANCE_SPLITS.load(std::sync::atomic::Ordering::SeqCst)
            && (name.starts_with("pane.split") || matches!(name.as_str(), "pane.close" | "client.close"))
        {
            self.fresh_view(&s).await;
            if let Some(view) = self.views.get(&s)
                && let Some(win) = active_window.as_deref().and_then(|w| window_of(view, w))
            {
                let layers = win["layers"].as_array();
                let target_layer = match &acted_layer {
                    Some((Some(lid), _)) => {
                        layers.and_then(|ls| ls.iter().find(|l| l["layer_id"].as_str() == Some(lid.as_str()))).cloned()
                    }
                    Some((None, true)) => layers.and_then(|ls| ls.iter().find(|l| l["kind"] == "tiled")).cloned(),
                    _ => win["focused_block_id"]
                        .as_str()
                        .and_then(|b| layer_of(view, b).map(|(_, l)| l))
                        .or_else(|| layers.and_then(|ls| ls.iter().find(|l| l["kind"] == "tiled")).cloned()),
                };
                if let Some(layer) = target_layer {
                    for resize in balanced_split_resizes(&layer["layout"]) {
                        let payload = resize.payload(&s);
                        if resize.overrides(created_split.as_deref(), requested) {
                            if self.control.call("session.resize_pane", payload).await.is_ok() {
                                let _ = self.inbox.send(HostInput::SplitBalanced { session: s.clone() });
                            }
                        } else {
                            self.control.send("session.resize_pane", payload);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn publish_view(&mut self) {
        self.dirty.view = true;
    }

    fn publish_blocks(&mut self) {
        self.dirty.blocks = true;
    }

    fn publish_sessions(&mut self) {
        self.dirty.sessions = true;
    }

    /// Every session with its tabs, for the sidebar, picker and palette.
    fn session_values(&self) -> Vec<Value> {
        self.order
            .iter()
            .map(|(id, label)| {
                let view = self.views.get(id).cloned().unwrap_or(Value::Null);
                let windows: Vec<Value> = view["windows"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|w| {
                        let blocks: Vec<Value> = w["layers"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .flat_map(|l| l["blocks"].as_array().cloned().unwrap_or_default())
                            .map(|b| b["block_id"].clone())
                            .collect();
                        json!({"window_id": w["window_id"], "label": w["label"],
                               "focused_block_id": w["focused_block_id"], "block_ids": blocks})
                    })
                    .collect();
                json!({"session_id": id, "label": label, "active_window_id": view["active_window_id"],
                       "windows": windows})
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_format_follows_the_server_and_off_omits_the_hold() {
        for rev in [23, 31, 32, 33, 41] {
            let payload = json!({"session_id": "s", "window_id": "w"});
            assert_eq!(close_payload(payload.clone(), rev, 0), payload);
            let close = close_payload(payload, rev, 120);
            assert_eq!(close["window_id"], "w");
            if rev < 33 {
                assert_eq!(close["undoable"], true);
                assert!(close.get("undoable_for_secs").is_none());
            } else {
                assert_eq!(close["undoable_for_secs"], 120);
                assert!(close.get("undoable").is_none());
            }
        }
    }

    #[test]
    fn closing_last_tab_protects_detached_blocks_and_other_panes() {
        let pane = json!({"block_id":"a", "window_id":"tab", "placement":"placed"});
        let other = json!({"block_id":"b", "window_id":"tab", "placement":"placed"});
        let single = json!({"blocks":[pane]});
        let split = json!({"blocks":[pane, other]});
        assert!(closes_entire_session(&single, "tab", Some("a")));
        assert!(!closes_entire_session(&split, "tab", Some("a")));
        assert!(closes_entire_session(&split, "tab", None));
        assert!(!closes_entire_session(&split, "stale", None));
        for list in [
            json!({"blocks":[pane, {"block_id":"x","placement":"detached"}]}),
            json!({"blocks":[pane, {"block_id":"x","window_id":"new","placement":"placed"}]}),
            json!({"blocks":[]}), json!({}),
        ] {
            assert!(!closes_entire_session(&list, "tab", None));
        }
    }

    #[test]
    fn moving_tabs_only_targets_a_different_session_on_the_same_server() {
        let order = ["a", "b", "c"].map(|s| (s.into(), String::new()));
        let dest = |source, action, id| transfer_destination(&order, source, action, &json!({"to_session_id": id}));
        assert_eq!(dest("a", "client.tab.move_to_previous_session", ""), Some("c"));
        assert_eq!(dest("a", "client.tab.move_to_next_session", ""), Some("b"));
        assert_eq!(dest("c", "client.tab.move_to_next_session", ""), Some("a"));
        assert_eq!(dest("b", "client.tab.move_to_session", "c"), Some("c"));
        assert_eq!(dest("a", "client.tab.move_to_session", "other-host"), None);
        assert_eq!(dest("a", "client.tab.move_to_session", "a"), None);
        assert_eq!(dest("stale", "client.tab.move_to_next_session", ""), None);
        assert_eq!(transfer_destination(&order[..1], "a", "client.tab.move_to_next_session", &Value::Null), None);
    }

    #[test]
    fn finds_a_panes_working_dir() {
        assert_eq!(working_dir(&json!({"pwd": "file://box/home/me/My%20Dir", "cwd": "/x"})).as_deref(), Some("/home/me/My Dir"));
        assert_eq!(working_dir(&json!({"pwd": "/srv/app"})).as_deref(), Some("/srv/app"));
        // No usable OSC 7 directory: the foreground program's.
        assert_eq!(working_dir(&json!({"pwd": "", "cwd": "/tmp/w"})).as_deref(), Some("/tmp/w"));
        assert_eq!(working_dir(&json!({"pwd": "file://box", "cwd": "/tmp/w"})).as_deref(), Some("/tmp/w"));
        assert_eq!(working_dir(&json!({"title": ""})), None);
        assert_eq!(percent_decode("a%2"), "a%2");
        assert_eq!(percent_decode("%zz%41"), "%zzA");
    }

    #[test]
    fn builds_default_tailscale_hostnames() {
        assert_eq!(default_tailscale_hostname("omarchy"), "omarchy-rex");
        assert_eq!(default_tailscale_hostname("Ryan's MacBook Pro"), "ryans-macbook-pro-rex");
        assert_eq!(default_tailscale_hostname("box.local"), "box-local-rex");
        assert_eq!(default_tailscale_hostname("my-box-rex"), "my-box-rex");
        assert_eq!(default_tailscale_hostname("   "), "rex");
        let long = "a".repeat(80);
        let ts = default_tailscale_hostname(&long);
        assert_eq!(ts.len(), 63);
        assert!(ts.ends_with("-rex"));
        assert_eq!(truncate_utf8_bytes("café", 4), "caf");
        assert_eq!(truncate_utf8_bytes("café", 5), "café");
    }

    #[test]
    fn splits_startup_command_with_quotes() {
        assert_eq!(split_shell_command(""), Vec::<String>::new());
        assert_eq!(split_shell_command("fish -l"), vec!["fish", "-l"]);
        assert_eq!(split_shell_command("/bin/zsh -c 'echo hello world'"), vec!["/bin/zsh", "-c", "echo hello world"]);
        assert_eq!(split_shell_command(r#"env "FOO=bar baz" bash\ -i"#), vec!["env", "FOO=bar baz", "bash -i"]);
    }

    #[test]
    fn balances_nested_splits_by_leaf_weight() {
        let layout = json!({
            "split": {
                "direction": "horizontal",
                "ratio": 0.5,
                "before": {"block_id": "b1"},
                "after": {
                    "split": {
                        "direction": "horizontal",
                        "ratio": 0.5,
                        "before": {"block_id": "b2"},
                        "after": {"block_id": "b3"}
                    }
                }
            }
        });
        let resizes = balanced_split_resizes(&layout);
        assert_eq!(resizes.len(), 1);
        assert_eq!(resizes[0].direction, "horizontal");
        assert_eq!(resizes[0].before, "b1");
        assert_eq!(resizes[0].after, "b2");
        assert!((resizes[0].ratio - (1.0 / 3.0)).abs() < 1e-6);
    }

    #[test]
    fn autobalance_only_reports_a_changed_request_for_the_created_split() {
        assert_eq!(split_ratio(&json!({})).unwrap(), None);
        for ratio in [json!(null), json!("0.35"), json!(0), json!(1), json!(35)] {
            assert!(split_ratio(&json!({ "ratio": ratio })).is_err());
        }
        let request = split_ratio(&json!({ "ratio": 0.35 })).unwrap();
        let mut layout = json!({ "split": {
            "split_id": "new", "direction": "vertical", "ratio": 0.35,
            "before": {"block_id": "a"}, "after": {"block_id": "b"}
        }});
        let resizes = balanced_split_resizes(&layout);
        assert_eq!(resizes.len(), 1);
        assert!(resizes[0].overrides(Some("new"), request));
        assert!(!resizes[0].overrides(Some("parent"), request));
        assert!(!resizes[0].overrides(Some("new"), None));
        assert!(!resizes[0].overrides(Some("new"), Some(0.4)));
        layout["split"]["ratio"] = json!(0.5);
        assert!(balanced_split_resizes(&layout).is_empty());
    }

    #[test]
    fn zoomed_share_and_first_leaf_do_not_recurse_on_leaves_or_null() {
        assert_eq!(first_leaf_id(&Value::Null), None);
        assert_eq!(first_leaf_id(&json!({})), None);

        let view = json!({
            "windows": [{
                "window_id": "w1",
                "zoomed_block_id": "b2",
                "layers": [{
                    "layer_id": "l1",
                    "kind": "tiled",
                    "blocks": [{"block_id": "b1"}, {"block_id": "b2"}],
                    "layout": {
                        "split": {
                            "direction": "horizontal",
                            "ratio": 0.5,
                            "before": {"block_id": "b1", "rect": [0.0, 0.0, 0.5, 1.0]},
                            "after": {"block_id": "b2", "rect": [0.5, 0.0, 0.5, 1.0]}
                        }
                    }
                }]
            }]
        });
        assert_eq!(zoomed_share(&view, "b2"), Some((0.5, 1.0)));
        assert_eq!(zoomed_share(&view, "b1"), None);
    }
}
