//! The connections behind the workspace: the local server plus each remote
//! host in the local server's host list.
//!
//! Every host runs in its own task, which owns that host's `State`: it
//! connects, bootstraps, applies events, runs the commands the hub routes to
//! it, and reconnects with backoff when the connection drops, such as when the
//! server restarts. A host that stops answering only stalls its own task.
//!
//! The hub never waits on a server. It routes commands to host tasks, keeps a
//! copy of what each host last published (so a host's last state stays on
//! screen while it's away), and merges every host's sessions for QML.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cxx_qt::{CxxQtThread, CxxQtType};
use cxx_qt_lib::{QByteArray, QString};
use rex_client::{ClientInfo, Control, Endpoint, Event};
use serde_json::{json, Map, Value};
use tokio::sync::{mpsc, oneshot, Notify};
use tokio::task::AbortHandle;

use super::forward::{Forwards, Link};
mod devices;
mod drops;
use super::{order_from, qobject, Command, Dirty, HostInput, PasteTarget, SharedOpened, State, SHELL};

pub(super) const LOCAL: &str = "local";

/// Every live control connection, so quitting can hang them all up at once
/// instead of waiting behind a host's queued work.
static LIVE: std::sync::Mutex<Vec<rex_client::Hangup>> = std::sync::Mutex::new(Vec::new());
/// Set while quitting, so no host starts a new connection.
static QUITTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Settings > General > Remote Control: off until QML enables it.
static REMOTE_CONTROL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn set_remote_control(enabled: bool) {
    REMOTE_CONTROL.store(enabled, std::sync::atomic::Ordering::SeqCst);
}

fn remote_control_enabled() -> bool {
    REMOTE_CONTROL.load(std::sync::atomic::Ordering::SeqCst)
}

/// Register a connection the moment its handshake finishes. One that opens
/// while the app is quitting is closed at once; `hang_up_all` still waits
/// for its close frame.
fn track(control: &Control) {
    let mut live = LIVE.lock().unwrap();
    live.retain(|c| !c.is_hung_up());
    live.push(control.hangup());
    if quitting() {
        control.close();
    }
}

/// Closes a tracked connection that's dropped before it's handed on: a
/// bootstrap that failed or timed out mustn't stay open in `LIVE`.
struct CloseUnlessKept(Option<Control>);

impl CloseUnlessKept {
    fn keep(mut self) {
        self.0 = None;
    }
}

impl Drop for CloseUnlessKept {
    fn drop(&mut self) {
        if let Some(control) = self.0.take() {
            control.close();
        }
    }
}

fn quitting() -> bool {
    QUITTING.load(std::sync::atomic::Ordering::SeqCst)
}

/// Handshakes under way. Quitting waits for these too: one that finishes
/// registers, sees `QUITTING` and hangs up.
static CONNECTING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Connect and register the connection before anything else can happen
/// to it. Refuses to start once the app is quitting.
async fn handshake(
    qt: &CxxQtThread<qobject::Workspace>,
    endpoint: &Endpoint,
    info: ClientInfo,
) -> rex_client::Result<(Control, rex_client::Welcome, mpsc::UnboundedReceiver<Event>)> {
    tracked(super::ssh::connect(qt, endpoint, info)).await
}

type Handshake = rex_client::Result<(Control, rex_client::Welcome, mpsc::UnboundedReceiver<Event>)>;

async fn tracked(connect: impl std::future::Future<Output = Handshake>) -> Handshake {
    struct Counted;
    impl Drop for Counted {
        fn drop(&mut self) {
            CONNECTING.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
    CONNECTING.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let _counted = Counted;
    if quitting() {
        return Err(rex_client::Error::Closed);
    }
    let connected = connect.await?;
    track(&connected.0);
    Ok(connected)
}

/// Close every control connection from any thread, and wait (up to
/// `deadline`) for each writer to send its close frame. A server then drops
/// this client at once instead of listing it as "connection lost".
pub(super) fn hang_up_all(deadline: Duration) {
    {
        // Under the lock, so a connection registering now either lands in
        // the list below or sees the flag and closes itself.
        let _live = LIVE.lock().unwrap();
        QUITTING.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    let until = std::time::Instant::now() + deadline;
    let mut closing: Vec<rex_client::Hangup> = Vec::new();
    loop {
        // Read the count before draining: a handshake registers before it
        // stops counting, so one that finishes after this read is either
        // in the drain below or still counted here.
        let connecting = CONNECTING.load(std::sync::atomic::Ordering::SeqCst);
        for control in std::mem::take(&mut *LIVE.lock().unwrap()) {
            control.close();
            closing.push(control);
        }
        closing.retain(|c| !c.is_hung_up());
        if (closing.is_empty() && connecting == 0) || std::time::Instant::now() >= until {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The client label from Settings, shared with every host task so each
/// hello (reconnects included) carries it.
type Label = Arc<Mutex<Option<String>>>;

fn effective_client_label(configured: &str, host: &str) -> String {
    let trimmed = configured.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    super::truncate_utf8_bytes(host.trim(), 64).to_string()
}

fn client_info(label: &Label) -> ClientInfo {
    ClientInfo {
        kind: "app".into(),
        platform: "linux".into(),
        name: "Little Arms".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        label: label.lock().unwrap().clone(),
    }
}

/// What the hub tells a host task.
pub(super) enum HostCmd {
    /// The host is listed: finish setting up and publish.
    Activate,
    /// The host is this computer or a duplicate: drop its sessions and
    /// hang up, so the same app doesn't show up twice in `client ls`. The
    /// task stays idle until its wake fires.
    Park,
    /// Show this session. `token` orders shows and hides; updates carry the
    /// last one the task saw, so the hub can tell stale ones apart.
    Show { token: u64, session: String },
    /// Another host is shown now.
    Hide { token: u64 },
    NewSession { token: u64, label: Option<String> },
    Command(Command),
    Theme(Value),
    /// The app is quitting: hang up cleanly and stay down.
    Quit,
    /// Dropped once handled: everything sent before it has been handled.
    Flush(std::sync::mpsc::Sender<()>),
    /// Verify the shortcut's named pane at its position in this host's input queue.
    VerifyImageFocus { connection: u64, session: String, block: String, revision: u64, done: oneshot::Sender<()> },
}

/// What changed on a host since its last update. `None` fields didn't.
struct Update {
    token: u64,
    current: String,
    attached: HashSet<String>,
    /// The first update after Activate.
    ready: bool,
    /// The task switched sessions by itself (session.new, a closed session).
    switched: bool,
    /// Non-empty when a one-shot `-e` command failed to start.
    launch_error: Option<String>,
    /// True once the one-shot `-e` command finished (succeeded or failed).
    launch_done: bool,
    view: Option<String>,
    blocks: Option<Map<String, Value>>,
    sessions: Option<(Vec<String>, Vec<Value>)>,
}

/// What host tasks (and helper tasks) tell the hub. `generation` drops
/// messages from a task the hub has since replaced.
enum HostMsg {
    Ready { key: String, generation: u64, control: Control, endpoint: Endpoint, status: Value },
    Update { key: String, generation: u64, update: Box<Update> },
    Lost { key: String, generation: u64, error: String },
    Failed { key: String, generation: u64, error: String, missing: bool, offer_retry: bool },
    Tailscale { key: String, generation: u64, status: Value },
    HostsChanged,
    HostList(Vec<Value>),
    /// A client_perform_requested event, for the UI to answer.
    Perform { key: String, request: Value },
    /// A close (`true`) or Undo Close (`false`) ran on this host through
    /// `rex do`, for the hub's close history.
    CloseHistory { key: String, close: bool },
    /// Text a focused pane's program copied, for the desktop clipboard.
    Clipboard { block: String, text: String },
    /// A link from openLink, ready to open (or not, with `error`).
    Link { key: String, url: String, original: String, forwarded: bool, error: String },
    ImageFinished(Result<(), rex_client::UploadError>),
    DropProgress(u64, usize, i32),
    DropFinished(u64, Result<(), String>),
}

/// The hub's copy of what a listed host last published.
#[derive(Default)]
struct Cache {
    current: String,
    attached: HashSet<String>,
    view: String,
    view_session: String,
    view_connection: Option<(u64, u64)>,
    blocks: Map<String, Value>,
    order: Vec<String>,
    sessions: Vec<Value>,
}

impl Cache {
    fn displayed_view(&self) -> Option<(&str, &str, String)> {
        if self.current.is_empty() || self.current != self.view_session || self.view.is_empty() {
            return None;
        }
        let token = self.view_connection.map(|(generation, connection)| connection_token(generation, connection))
            .unwrap_or_default();
        Some((&self.view, &self.current, token))
    }

    fn has_terminal(&self, session: &str, block: &str) -> bool {
        self.attached.contains(session) && self.blocks.contains_key(block) && self.sessions.iter().any(|s| {
            s["session_id"].as_str() == Some(session)
                && s["windows"].as_array().into_iter().flatten().any(|w| {
                    w["block_ids"].as_array().into_iter().flatten().any(|b| b.as_str() == Some(block))
                })
        })
    }
}

/// A host's connection, whether or not it's up right now.
struct Slot {
    key: String,
    /// The hosts.list entry, for remote hosts; round-tripped on edits.
    record: Value,
    label: String,
    endpoints: Vec<String>,
    /// connecting, online, reconnecting, offline, this_computer (a saved
    /// host that turned out to be the local server), or duplicate (the same
    /// server as another host; `error` names it).
    phase: &'static str,
    missing: bool,
    error: String,
    status: Value,
    endpoint: Option<Endpoint>,
    control: Option<Control>,
    cache: Option<Cache>,
    /// The blocks the host's task opened streams for; see `Opened`.
    opened: SharedOpened,
    /// Port forwards for the host's localhost links.
    forwards: Forwards,
    generation: u64,
    /// Incremented on every successful control connection, including reconnects.
    connection: u64,
    /// The new connection has published its own views, not the retained cache.
    image_ready: bool,
    /// The last show/hide token sent to this host.
    token: u64,
    wake: Arc<Notify>,
    inbox: mpsc::UnboundedSender<HostInput>,
    task: AbortHandle,
}

impl Slot {
    fn local(&self) -> bool {
        self.key == LOCAL
    }
    fn local_files(&self) -> bool {
        // REX_SERVER can point the default slot at a remote machine.
        self.local() && matches!(self.endpoint, Some(Endpoint::Unix(_)))
    }
    fn listed(&self) -> bool {
        self.cache.is_some() && !self.parked()
    }
    fn parked(&self) -> bool {
        self.phase == "this_computer" || self.phase == "duplicate"
    }
    fn send(&self, cmd: HostCmd) {
        let _ = self.inbox.send(HostInput::Hub(cmd));
    }
}

// Restoring server state on another host can duplicate session IDs. A named
// host is mandatory when supplied, even if its session has since disappeared.
fn session_slot<'a>(slots: &'a [Slot], active: &str, host: &str, session: &str) -> Option<&'a Slot> {
    let holds = |s: &&Slot| s.listed() && s.cache.as_ref().is_some_and(|c| c.attached.contains(session));
    if !host.is_empty() {
        return slots.iter().find(|s| s.key == host).filter(holds);
    }
    slots.iter().find(|s| s.key == active).filter(holds).or_else(|| slots.iter().find(holds))
}

// The local server supplies the saved host list. Until it does, its failure
// is what blocks startup of a Quick Terminal on a saved host.
fn status_slot<'a>(slots: &'a [Slot], active: &str) -> Option<&'a Slot> {
    slots.iter().find(|s| s.key == active)
        .or_else(|| slots.iter().find(|s| s.local() && s.phase == "offline"))
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct ImagePaste {
    target: PasteTarget,
    token: String,
    // Closing this receiver interrupts the transfer, without a polling task.
    live: Option<oneshot::Receiver<()>>,
}

struct Hub {
    qt: CxxQtThread<qobject::Workspace>,
    drops: Vec<drops::Batch>,
    image: Option<ImagePaste>,
    tx: mpsc::UnboundedSender<HostMsg>,
    /// The local server first, then remote hosts sorted by label.
    slots: Vec<Slot>,
    /// The host whose session is shown.
    active: String,
    preferred: String,
    theme: Option<Value>,
    label: Label,
    next_generation: u64,
    next_token: u64,
    dirty: Dirty,
    published_status: String,
    /// Set once the user picks a session, so a slow host can't steal the view.
    user_switched: bool,
    /// The hosts of the closes sent, newest last, where Undo Close goes:
    /// closing a host's last session shows another host, but each close is
    /// undone on the server that made it.
    closes: Vec<String>,
}

pub(super) async fn run(
    mut commands: mpsc::UnboundedReceiver<Command>,
    qt: CxxQtThread<qobject::Workspace>,
    preferred: String,
    label: String,
    launch: Option<super::LaunchCommand>,
) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let host = super::system_hostname();
    let effective_label = effective_client_label(&label, &host);
    let has_launch = launch.is_some();
    let mut hub = Hub {
        qt,
        image: None,
        drops: Vec::new(),
        tx,
        slots: Vec::new(),
        active: super::QUICK.get().map(|q| q.0.clone()).unwrap_or_else(|| LOCAL.into()),
        // A `-e` launch owns this window: don't jump to a remembered session.
        preferred: if has_launch { String::new() } else { preferred },
        theme: None,
        label: Arc::new(Mutex::new((!effective_label.is_empty()).then_some(effective_label))),
        next_generation: 1,
        next_token: 1,
        dirty: Dirty::default(),
        published_status: String::new(),
        user_switched: has_launch,
        closes: Vec::new(),
    };
    hub.add_slot_with_launch(LOCAL.into(), Value::Null, host, Vec::new(), launch);
    hub.publish_all();

    // Nothing in here waits on a server; host tasks do that.
    loop {
        tokio::select! {
            cmd = commands.recv() => {
                let Some(cmd) = cmd else { break };
                hub.command(cmd);
            }
            msg = rx.recv() => {
                let Some(msg) = msg else { break };
                hub.host_msg(msg);
                hub.invalidate_image_target();
                hub.invalidate_drops();
            }
        }
        hub.publish_dirty();
    }
}

type Connected = (Control, Endpoint, mpsc::UnboundedReceiver<Event>, Value, Value);

/// Connect to the first endpoint that answers and attach to every session.
async fn connect(
    qt: &CxxQtThread<qobject::Workspace>, local: bool, endpoints: &[String], info: ClientInfo,
) -> rex_client::Result<Connected> {
    let candidates: Vec<Endpoint> = if local {
        rex_client::local_endpoints().await?
    } else {
        let mut all = Vec::new();
        for e in endpoints {
            match Endpoint::parse(e) {
                Ok(mut eps) => all.append(&mut eps),
                Err(err) => eprintln!("little-arms: {e}: {err}"),
            }
        }
        all
    };
    let mut last = rex_client::Error::Protocol("no addresses".into());
    for endpoint in candidates {
        let attempt = async {
            let (control, welcome, events) = handshake(qt, &endpoint, info.clone()).await?;
            let guard = CloseUnlessKept(Some(control.clone()));
            let listed = control.call("session.list", json!({})).await?;
            let ids: Vec<Value> = listed["sessions"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| s["session_id"].clone())
                .collect();
            let mut boot = control
                .call("session.bootstrap", json!({"event_scope": "session", "attach_session_ids": ids}))
                .await?;
            // Our client id, so we can tell which blocks we own. Carried
            // along with the bootstrap for `State::rebind`.
            if let Some(id) = welcome.client.as_ref().and_then(|c| c["id"].as_str()) {
                boot["little_arms_client_id"] = id.into();
            }
            let status = match boot.get("server_status").filter(|v| v.is_object()) {
                Some(s) => s.clone(),
                None => control.call("server.status", json!({})).await.unwrap_or(Value::Null),
            };
            guard.keep();
            Ok::<_, rex_client::Error>((control, events, boot, status))
        };
        // SSH has its own connection deadline, extended for an approval.
        let timeout = if matches!(endpoint, Endpoint::Ssh { .. }) { 240 } else if local { 10 } else { 20 };
        match tokio::time::timeout(Duration::from_secs(timeout), attempt).await {
            Ok(Ok((control, events, boot, status))) => return Ok((control, endpoint, events, boot, status)),
            Ok(Err(e @ rex_client::Error::SshApproval(_))) => return Err(e),
            Ok(Err(e)) => last = e,
            Err(_) if matches!(endpoint, Endpoint::Ssh { .. }) => return Err(rex_client::Error::SshApproval("connection timed out")),
            Err(_) => last = rex_client::Error::Protocol(format!("timed out reaching {}", endpoint.display())),
        }
    }
    Err(last)
}

/// One host's task: its connection and its sessions.
struct HostTask {
    qt: CxxQtThread<qobject::Workspace>,
    key: String,
    generation: u64,
    local: bool,
    endpoints: Vec<String>,
    wake: Arc<Notify>,
    label: Label,
    hub: mpsc::UnboundedSender<HostMsg>,
    me: mpsc::UnboundedSender<HostInput>,
    opened: SharedOpened,
    forwards: Forwards,
    state: Option<State>,
    /// Matches the hub's Ready count, even when parking discards State.
    connection: u64,
    theme: Option<Value>,
    /// The last show/hide token from the hub.
    token: u64,
    /// Whether the hub has listed this connection (Some(true)), parked it
    /// (Some(false)), or not decided yet.
    decided: Option<bool>,
    /// Parked by the hub: no connection until `wake` fires.
    parked: bool,
    ready: bool,
    switched: bool,
    /// One-shot `-e` command for the local server, consumed on first activate.
    launch: Option<super::LaunchCommand>,
    /// Failure from the one-shot `-e` command, flushed to the UI once.
    launch_error: Option<String>,
    /// Set once the one-shot `-e` command has been attempted, flushed once.
    launch_done: bool,
}

impl HostTask {
    async fn run(mut self, mut inbox: mpsc::UnboundedReceiver<HostInput>) {
        let mut delay = Duration::from_millis(400);
        let endpoints = self.endpoints.clone();
        let wake = self.wake.clone();
        loop {
            if self.parked {
                loop {
                    tokio::select! {
                        _ = wake.notified() => break,
                        input = inbox.recv() => {
                            let Some(input) = input else { return };
                            self.input(input).await;
                        }
                    }
                }
                self.parked = false;
                delay = Duration::from_millis(400);
            }
            if quitting() {
                return;
            }
            // Keep taking commands while connecting, so a slow host still
            // follows show/hide and theme changes.
            let qt = self.qt.clone();
            let connecting = connect(&qt, self.local, &endpoints, client_info(&self.label));
            tokio::pin!(connecting);
            let result = loop {
                tokio::select! {
                    r = &mut connecting => break r,
                    // A Retry while already connecting is not permission
                    // to repeat a failed or canceled challenge later.
                    _ = wake.notified() => {},
                    input = inbox.recv() => {
                        let Some(input) = input else { return };
                        self.input(input).await;
                        self.flush();
                    }
                }
            };

            match result {
                Ok((control, endpoint, mut events, boot, status)) => {
                    if quitting() {
                        control.close();
                        return;
                    }
                    delay = Duration::from_millis(400);
                    self.decided = None;
                    self.connection = self.connection.checked_add(1).expect("connection generation exhausted");
                    let st = self.state.get_or_insert_with(|| {
                        State::new(control.clone(), endpoint.clone(), self.local, self.me.clone(), self.opened.clone())
                    });
                    st.rebind(control.clone(), endpoint.clone(), connection_token(self.generation, self.connection), &boot);
                    st.theme = self.theme.clone().or(st.theme.take());
                    st.attach_missing().await;
                    let ready = HostMsg::Ready { key: self.key.clone(), generation: self.generation, control, endpoint, status };
                    if self.hub.send(ready).is_err() {
                        return;
                    }
                    // Events that arrive before the hub lists or parks us.
                    let mut held = Vec::new();
                    loop {
                        tokio::select! {
                            event = events.recv() => {
                                let Some(event) = event else { break };
                                match self.decided {
                                    None => held.push(event),
                                    Some(_) => self.event(event).await,
                                }
                            }
                            input = inbox.recv() => {
                                let Some(input) = input else { return };
                                let undecided = self.decided.is_none();
                                self.input(input).await;
                                if self.parked {
                                    break;
                                }
                                if undecided && self.decided.is_some() {
                                    for event in std::mem::take(&mut held) {
                                        self.event(event).await;
                                    }
                                }
                            }
                        }
                        self.flush();
                    }
                    if self.parked {
                        continue;
                    }
                    let lost = HostMsg::Lost { key: self.key.clone(), generation: self.generation, error: "connection closed".into() };
                    if self.hub.send(lost).is_err() {
                        return;
                    }
                }
                Err(e) => {
                    if matches!(e, rex_client::Error::SshApproval(_)) {
                        self.parked = true;
                    }
                    let missing = matches!(e, rex_client::Error::LocalServerMissing);
                    let offer_retry = self.parked && !matches!(e, rex_client::Error::SshApproval(super::ssh::CANCELED));
                    let failed = HostMsg::Failed {
                        key: self.key.clone(), generation: self.generation, error: e.to_string(), missing, offer_retry,
                    };
                    if self.hub.send(failed).is_err() {
                        return;
                    }
                    if self.parked { continue; }
                }
            }

            let sleep = tokio::time::sleep(delay);
            tokio::pin!(sleep);
            loop {
                tokio::select! {
                    _ = &mut sleep => break,
                    _ = wake.notified() => break,
                    input = inbox.recv() => {
                        let Some(input) = input else { return };
                        self.input(input).await;
                        if self.parked {
                            break;
                        }
                        self.flush();
                    }
                }
            }
            delay = (delay * 2).min(Duration::from_secs(10));
        }
    }

    async fn event(&mut self, event: Event) {
        match event.kind.as_str() {
            "hosts_changed" if self.local => {
                let _ = self.hub.send(HostMsg::HostsChanged);
            }
            "client_perform_requested" => {
                if !remote_control_enabled() {
                    if let Some(st) = self.state.as_ref() {
                        st.control.send(
                            "client.reply",
                            json!({
                                "call_id": event.payload["call_id"],
                                "error": {
                                    "code": "refused",
                                    "message": "Remote Control is turned off in Settings > General"
                                }
                            }),
                        );
                    }
                    return;
                }
                // Pane, tab and session actions run here and reply when the
                // server has answered; the rest (Settings, the palette,
                // switching sessions across hosts) belong to the UI.
                let name = event.payload["action"].as_str().unwrap_or_default();
                let args = event.payload.get("args").cloned().unwrap_or(Value::Null);
                match self.state.as_mut() {
                    Some(st) if State::runs_action(name, &args) => {
                        // Into the history when it's sent, as the UI's closes
                        // are, so the two keep the order they went out in.
                        let close = matches!(name, "pane.close" | "client.close" | "client.tab.close" | "session.close");
                        if (close && super::SESSION_OPTIONS.lock().unwrap().undo_secs > 0)
                            || matches!(name, "client.undo_close" | "session.undo_close")
                        {
                            let _ = self.hub.send(HostMsg::CloseHistory { key: self.key.clone(), close });
                        }
                        // One that shows another session here (Undo Close
                        // reopening one) shows this host too, as from the UI.
                        let before = st.current.clone();
                        st.perform(&event.payload).await;
                        if st.current != before && !st.current.is_empty() {
                            self.switched = true;
                        }
                    }
                    _ => {
                        let mut request = event.payload.clone();
                        request["connection"] = connection_token(self.generation, self.connection).into();
                        let _ = self.hub.send(HostMsg::Perform { key: self.key.clone(), request });
                    }
                }
            }
            "tailscale_status_changed" => {
                let status = event.payload.get("tailscale").cloned().unwrap_or(event.payload.clone());
                let _ = self.hub.send(HostMsg::Tailscale { key: self.key.clone(), generation: self.generation, status });
            }
            _ => {
                if self.decided != Some(true) {
                    return;
                }
                if let Some(st) = self.state.as_mut() {
                    let before = st.current.clone();
                    st.handle_event(event).await;
                    if st.current != before && !st.current.is_empty() {
                        self.switched = true;
                    }
                    for (block, copy) in std::mem::take(&mut st.clipboard) {
                        self.copy_to_clipboard(block, copy);
                    }
                }
            }
        }
    }

    async fn input(&mut self, input: HostInput) {
        match input {
            HostInput::SplitBalanced { session } => {
                let _ = self.qt.queue(move |ws| ws.split_balanced(QString::from(&session)));
            }
            HostInput::StreamEnded { block, connection, stream, healthy } => {
                if let Some(st) = self.state.as_mut() {
                    st.stream_ended(block, connection, stream, healthy);
                }
            }
            HostInput::RetryStream { block, connection, retry } => {
                if let Some(st) = self.state.as_mut() {
                    st.retry_stream(block, connection, retry);
                }
            }
            HostInput::Vanished { blocks } => {
                if let Some(st) = self.state.as_mut() {
                    st.vanished(blocks);
                }
            }
            HostInput::Hub(cmd) => self.hub_cmd(cmd).await,
        }
    }

    async fn hub_cmd(&mut self, cmd: HostCmd) {
        match cmd {
            HostCmd::Activate => {
                self.decided = Some(true);
                self.activate().await;
            }
            HostCmd::Park => {
                // Its sessions are another host's; don't free their emulators.
                self.decided = Some(false);
                self.parked = true;
                if let Some(st) = self.state.take() {
                    st.control.close();
                }
            }
            HostCmd::Quit => {
                // A close frame, not a dropped socket, so the server forgets
                // this client instead of keeping it as "connection lost".
                self.parked = true;
                if let Some(st) = self.state.take() {
                    st.control.close();
                }
            }
            HostCmd::Theme(theme) => {
                self.theme = Some(theme.clone());
                if let Some(st) = self.state.as_mut() {
                    let _ = st.handle_command(Command::Theme(theme)).await;
                }
            }
            HostCmd::Show { token, session } => {
                self.token = token;
                if let Some(st) = self.state.as_mut() {
                    if st.current != session {
                        if let Err(e) = st.switch_to(&session).await {
                            eprintln!("little-arms: {e}");
                        }
                    } else {
                        st.show_current().await;
                    }
                    st.publish_view();
                }
            }
            HostCmd::Hide { token } => {
                self.token = token;
                if let Some(st) = self.state.as_mut() {
                    st.current.clear();
                    st.publish_view();
                }
            }
            HostCmd::NewSession { token, label } => {
                self.token = token;
                if let Some(st) = self.state.as_mut() {
                    if let Err(e) = st.new_session(label.as_deref()).await {
                        eprintln!("little-arms: {e}");
                    }
                    st.publish_view();
                }
            }
            // Answered once the server has answered what came before it (a
            // held button's release): written isn't enough, since the server
            // can drop a request it reads alongside the close.
            HostCmd::Flush(_done) => {
                // Terminal input only (keys, text, paste, mouse); a slow
                // Settings call mustn't hold up quitting.
                if let Some(st) = self.state.as_ref() {
                    st.control.settled(&["client.key", "block.event"], Duration::from_millis(350)).await;
                }
            }
            HostCmd::VerifyImageFocus { connection, session, block, revision, done } => {
                let Some(st) = self.state.as_ref() else { return };
                if self.decided != Some(true) || self.connection != connection || st.current != session || done.is_closed()
                    || focused_image_revision(st.view(), &session, &block) != Some(revision) { return; }
                // session.view is unordered. Queue a read-only block action behind earlier
                // keys and focus moves before handing the socket back to normal input.
                let ordered = st.control.clone().with_timeout(VERIFY_TIMEOUT).start("client.action", json!({
                    "action": "com.superlogical.terminal.title", "session_id": session, "block_id": block
                }));
                tokio::spawn(async move { if ordered.await.is_ok() { let _ = done.send(()); } });
            }
            HostCmd::Command(Command::OpenLink(block, url)) => self.open_link(&block, url),
            HostCmd::Command(cmd) => {
                let Some(st) = self.state.as_mut() else { return };
                let before = st.current.clone();
                if let Err(e) = st.handle_command(cmd).await {
                    eprintln!("little-arms: {e}");
                }
                if st.current != before && !st.current.is_empty() {
                    self.switched = true;
                }
            }
        }
    }

    /// Send a program's copy to the desktop clipboard. Rex leaves a big
    /// copy's text out of the event; read it in parts by its id. Copies past
    /// MAX_COPY are dropped rather than read.
    fn copy_to_clipboard(&self, block: String, copy: Value) {
        const MAX_COPY: u64 = 4 << 20;
        let hub = self.hub.clone();
        if let Some(text) = copy["text"].as_str() {
            let _ = hub.send(HostMsg::Clipboard { block, text: text.to_string() });
            return;
        }
        if copy["bytes"].as_u64().unwrap_or(0) > MAX_COPY {
            eprintln!("little-arms: not copying {} bytes a program sent to the clipboard", copy["bytes"]);
            return;
        }
        let (Some(st), Some(id)) = (self.state.as_ref(), copy["id"].as_u64()) else { return };
        let Some(session) = st.session_of(&block) else { return };
        let control = st.control.clone();
        tokio::spawn(async move {
            let mut text = String::new();
            loop {
                let args = json!({"id": id, "offset": text.len(), "max_bytes": 983040});
                let read = control
                    .call("com.superlogical.terminal.clipboard_read",
                          json!({"session_id": session, "block_id": block, "args": args}))
                    .await;
                let Ok(part) = read else {
                    eprintln!("little-arms: couldn't read a copied text: {}", read.unwrap_err());
                    return;
                };
                let data = part["data"].as_str().unwrap_or_default();
                text.push_str(data);
                if text.len() as u64 > MAX_COPY {
                    return;
                }
                if part["eof"].as_bool().unwrap_or(true) || data.is_empty() {
                    break;
                }
            }
            let _ = hub.send(HostMsg::Clipboard { block, text });
        });
    }

    /// Open a link from one of this host's terminals. Answers with
    /// HostMsg::Link once there's a URL to open.
    fn open_link(&mut self, block: &str, url: String) {
        let hub = self.hub.clone();
        let key = self.key.clone();
        let reply = move |to: String, original: String, forwarded: bool, error: String| {
            let _ = hub.send(HostMsg::Link { key, url: to, original, forwarded, error });
        };
        // A bare localhost:3000 is a web address. Only a scheme at the very
        // start counts, so localhost:3000?next=https://x is still bare.
        let url = if super::forward::scheme_of(&url).is_some() { url } else { format!("http://{url}") };
        let link = Link::parse(&url);
        let local = self.local && self.state.as_ref().is_some_and(|st| matches!(st.endpoint, Endpoint::Unix(_)));
        let scheme = super::forward::scheme_of(&url).unwrap_or_default();
        if scheme.is_empty() {
            reply(String::new(), url, false, "Little Arms doesn't open links without a scheme".into());
            return;
        }
        // A remote host's file is on that computer, not this one.
        if scheme == "file" && !local {
            reply(String::new(), url, false, "that file is on the other computer".into());
            return;
        }
        let Some(link) = link.filter(|l| !local && l.is_local_web()) else {
            reply(url.clone(), url, false, String::new());
            return;
        };
        let Some(st) = self.state.as_ref() else {
            reply(String::new(), url, false, "the host isn't connected".into());
            return;
        };
        let server = st.endpoint.address();
        let session = st.session_of(block);
        let forwards = self.forwards.clone();
        tokio::spawn(async move {
            match forwards.open(&server, session.as_deref(), &url, &link).await {
                Ok(opened) => reply(opened.url, url, opened.new, String::new()),
                Err(e) => reply(String::new(), url, false, e),
            }
        });
    }

    /// Finish connecting, once the hub has listed us.
    async fn activate(&mut self) {
        let Some(st) = self.state.as_mut() else { return };
        if self.local
            && let Some(launch) = self.launch.take()
        {
            let mut opts = json!({
                "shell": "none",
                "command": launch.argv,
            });
            if let Some(cwd) = launch.cwd {
                opts["cwd"] = cwd.into();
            }
            match st
                .control
                .call(
                    "session.create",
                    json!({"initial_windows": [{"layout": {"block": {"flavor": SHELL, "options": opts}}}]}),
                )
                .await
            {
                Ok(created) => {
                    if let Some(id) = created["session_id"].as_str() {
                        let _ = st.attach(id).await;
                        st.refresh_order().await;
                        if st.views.contains_key(id) {
                            st.current = id.to_string();
                            self.switched = true;
                        }
                    }
                }
                Err(e) => {
                    eprintln!("little-arms: -e: {e}");
                    let cmd = launch.argv.first().map(String::as_str).unwrap_or_default();
                    self.launch_error = Some(format!("Couldn't run {cmd}: {e}"));
                }
            }
            self.launch_done = true;
        }
        if let Some((host, remembered)) = super::QUICK.get() {
            if host == &self.key && (st.current.is_empty() || !st.views.contains_key(&st.current)) {
                if st.views.contains_key(remembered) {
                    st.current = remembered.clone();
                } else if let Err(e) = st.new_session(Some("Quick Terminal")).await {
                    self.launch_error = Some(format!("Couldn’t start Quick Terminal: {e}"));
                }
            }
        } else if self.local && st.order.is_empty() && self.launch_error.is_none()
            && !super::LINK_LAUNCH.load(std::sync::atomic::Ordering::Relaxed) {
            // A fresh server: make a first session with one shell.
            let initial = super::initial_shell(true);
            let created = st
                .control
                .call("session.create", json!({"initial_windows": [{"layout": initial}]}))
                .await;
            if let Ok(created) = created
                && let Some(id) = created["session_id"].as_str()
            {
                let _ = st.attach(id).await;
            }
            st.refresh_order().await;
        }
        let current = st.current.clone();
        if !current.is_empty() && st.views.contains_key(&current) {
            // Shown before the connection dropped (or just launched by `-e`):
            // show it and fill in the other sessions' titles for the sidebar.
            st.show_current().await;
            st.resync_sizes(State::terminal_blocks(st.view())).await;
            for (id, _) in st.order.clone() {
                if id != current {
                    st.lookup_titles(&id).await;
                }
            }
        } else {
            st.current.clear();
            for (id, _) in st.order.clone() {
                st.lookup_titles(&id).await;
            }
        }
        st.dirty = Dirty { view: true, blocks: true, sessions: true };
        self.ready = true;
    }

    /// Send the hub whatever changed.
    fn flush(&mut self) {
        let Some(st) = self.state.as_mut() else { return };
        if self.decided != Some(true) {
            return;
        }
        let dirty = std::mem::take(&mut st.dirty);
        if !(dirty.view
            || dirty.blocks
            || dirty.sessions
            || self.ready
            || self.switched
            || self.launch_error.is_some()
            || self.launch_done)
        {
            return;
        }
        let update = Update {
            token: self.token,
            current: st.current.clone(),
            attached: st.views.keys().cloned().collect(),
            ready: std::mem::take(&mut self.ready),
            switched: std::mem::take(&mut self.switched),
            launch_error: self.launch_error.take(),
            launch_done: std::mem::take(&mut self.launch_done),
            view: dirty.view.then(|| st.view().to_string()),
            blocks: dirty.blocks.then(|| st.blocks.iter().map(|(k, v)| (k.clone(), v.clone())).collect()),
            sessions: dirty
                .sessions
                .then(|| (st.order.iter().map(|(id, _)| id.clone()).collect(), st.session_values())),
        };
        let _ = self.hub.send(HostMsg::Update { key: self.key.clone(), generation: self.generation, update: Box::new(update) });
    }
}

impl State {
    fn new(
        control: Control,
        endpoint: Endpoint,
        local: bool,
        inbox: mpsc::UnboundedSender<HostInput>,
        opened: SharedOpened,
    ) -> State {
        State {
            control,
            clipboard: Vec::new(),
            endpoint,
            local,
            dirty: Dirty::default(),
            current: String::new(),
            order: Vec::new(),
            views: HashMap::new(),
            attached: HashSet::new(),
            blocks: HashMap::new(),
            streams: HashMap::new(),
            wanted: HashSet::new(),
            retry_pending: HashMap::new(),
            next_retry: 0,
            vanishing: HashMap::new(),
            next_vanish: 0,
            retries: HashMap::new(),
            next_stream: 1,
            connection: 0,
            connection_token: String::new(),
            owned: HashMap::new(),
            me: String::new(),
            sizes: HashMap::new(),
            theme: None,
            known: HashSet::new(),
            inbox,
            opened,
        }
    }

    /// Take a fresh connection's bootstrap. Streams and ownership belong to
    /// the old connection, so they start over; sizes are kept and re-sent.
    fn rebind(&mut self, control: Control, endpoint: Endpoint, connection_token: String, boot: &Value) {
        self.control = control;
        self.endpoint = endpoint;
        self.connection_token = connection_token;
        self.connection += 1;
        // Streams belong to the old connection; remember which blocks had
        // one, so background tabs keep streaming (and notifying) after a
        // reconnect, not only the one on screen.
        let had: Vec<String> = self.wanted.iter().cloned().collect();
        self.streams.clear();
        self.retries.clear();
        self.retry_pending.clear();
        self.owned.clear();
        self.me = boot["little_arms_client_id"].as_str().unwrap_or_default().to_string();
        // Titles and programs may have changed while we were away (a server
        // restart resumes programs), so look them up again.
        self.blocks.clear();
        self.views.clear();
        self.attached.clear();
        for attached in boot["attached_sessions"].as_array().into_iter().flatten() {
            if let Some(id) = attached["session"]["session_id"].as_str() {
                self.views.insert(id.to_string(), attached["view"].clone());
                self.attached.insert(id.to_string());
            }
        }
        self.order = order_from(&boot["attach_all"]["sessions"]);
        // Blocks closed while we were away.
        self.prune();
        self.dirty = Dirty { view: true, blocks: true, sessions: true };
        for block in had {
            if self.streams.contains_key(&block) {
                continue;
            }
            if let Some(session) = self.session_of(&block) {
                self.open_stream(session, block);
            }
        }
    }

    /// Get back in line for the shown terminals and send their sizes, after
    /// a reconnect. Typing in one takes it.
    pub(super) async fn resync_sizes(&mut self, blocks: Vec<String>) {
        let current = self.current.clone();
        for block in blocks {
            if let Some(&(cols, rows, cw, ch)) = self.sizes.get(&block) {
                self.own(&block, false).await;
                self.control.send(
                    "com.superlogical.terminal.resize",
                    json!({"session_id": current, "block_id": block,
                           "args": {"columns": cols, "rows": rows, "cell_width_px": cw, "cell_height_px": ch}}),
                );
            }
        }
    }
}

pub(super) const TARGET_LOST: &str = "The original terminal is no longer connected or available.";
pub(super) const FOCUS_UNVERIFIED: &str = "Could not verify terminal focus. Use Paste from the intended pane’s menu.";
const VERIFY_TIMEOUT: Duration = Duration::from_secs(5);

fn connection_token(generation: u64, connection: u64) -> String {
    format!("{generation}:{connection}")
}

fn matches_connection(generation: u64, connection: u64, token: &str) -> bool {
    token == connection_token(generation, connection)
}

fn pinned_slot<'a>(slots: &'a [Slot], host: &str, session: &str, block: &str, connection: &str) -> Option<&'a Slot> {
    slots.iter().find(|slot| slot.key == host).filter(|slot| {
        slot.phase == "online" && slot.image_ready
            && matches_connection(slot.generation, slot.connection, connection)
            && slot.cache.as_ref().is_some_and(|cache| cache.has_terminal(session, block))
    })
}

fn image_view_matches(view: &Value, block: &str, typed: bool) -> bool {
    if !typed {
        return State::terminal_blocks(view).iter().any(|b| b == block);
    }
    super::focused_block(view) == Some(block) && view["windows"].as_array().into_iter().flatten()
        .find(|window| window["window_id"] == view["active_window_id"])
        .is_some_and(|window| window["layers"].as_array().into_iter().flatten()
            .flat_map(|layer| layer["blocks"].as_array().into_iter().flatten())
            .any(|pane| pane["block_id"].as_str() == Some(block) && pane["creator_name"] == super::TERMINAL))
}

fn focused_image_revision(view: &Value, session: &str, block: &str) -> Option<u64> {
    if view["session_id"].as_str() != Some(session) || !image_view_matches(view, block, true) { return None; }
    view["revision"].as_u64()
}

impl Hub {
    fn image_status(&self, token: &str, state: &str, message: &str) {
        let (token, state, message) = (QString::from(token), QString::from(state), QString::from(message));
        let _ = self.qt.queue(move |ws| ws.image_paste_status(token, state, message));
    }

    fn invalidate_image_target(&mut self) {
        if let Some(image) = &mut self.image && image.live.is_some() {
            let t = &image.target;
            if pinned_slot(&self.slots, &t.host, &t.session, &t.block, &t.connection)
                .and_then(|s| s.control.as_ref()).is_none_or(Control::is_closed) {
                image.live = None;
            }
        }
    }

    fn upload_image(&mut self, token: String, target: PasteTarget, focus: Option<u64>, name: String, data: QByteArray) {
        use rex_client::UploadError::{Known, Uncertain};
        if self.image.is_some() {
            self.image_status(&token, "error", "Another image paste is in progress.");
            return;
        }
        let Some(slot) = pinned_slot(&self.slots, &target.host, &target.session, &target.block, &target.connection)
            .filter(|s| focus.is_none() || s.key == self.active) else {
            self.image_status(&token, "error", TARGET_LOST);
            return;
        };
        let (Some(control), Some(endpoint)) = (slot.control.clone().filter(|c| !c.is_closed()), slot.endpoint.clone()) else {
            self.image_status(&token, "error", TARGET_LOST);
            return;
        };
        let session = target.session.clone();
        let block = target.block.clone();
        let fence = focus.map(|revision| {
            let (done, wait) = oneshot::channel();
            slot.send(HostCmd::VerifyImageFocus { connection: slot.connection, session: session.clone(), block: block.clone(), revision, done });
            wait
        });
        let (mut live, receiver) = oneshot::channel();
        self.image_status(&token, "uploading", "Uploading image to the terminal.");
        self.image = Some(ImagePaste { target, token, live: Some(receiver) });
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = async {
                if let Some(wait) = fence && !matches!(tokio::time::timeout(VERIFY_TIMEOUT, wait).await, Ok(Ok(()))) {
                    return Err(Known(FOCUS_UNVERIFIED));
                }
                if live.is_closed() || control.is_closed() { return Err(Known(TARGET_LOST)); }
                let view = control.clone().with_timeout(VERIFY_TIMEOUT).call("session.view", json!({"session_id": session})).await
                    .map_err(|_| Known(TARGET_LOST))?;
                if live.is_closed() || control.is_closed() || view["session_id"] != session || !image_view_matches(&view, &block, false) {
                    return Err(Known(TARGET_LOST));
                }
                if focus.is_some() && focused_image_revision(&view, &session, &block) != focus { return Err(Known(FOCUS_UNVERIFIED)); }
                tokio::select! {
                    biased;
                    _ = live.closed() => Err(Uncertain(TARGET_LOST)),
                    result = rex_client::upload_terminal(&control, &endpoint, &session, &block, &name, data.as_slice()) => result,
                }
            }.await;
            let _ = tx.send(HostMsg::ImageFinished(result));
        });
    }

    fn add_slot(&mut self, key: String, record: Value, label: String, endpoints: Vec<String>) {
        self.add_slot_with_launch(key, record, label, endpoints, None);
    }

    fn add_slot_with_launch(
        &mut self,
        key: String,
        record: Value,
        label: String,
        endpoints: Vec<String>,
        launch: Option<super::LaunchCommand>,
    ) {
        let generation = self.next_generation;
        self.next_generation += 1;
        let wake = Arc::new(Notify::new());
        let opened = SharedOpened::default();
        let forwards = Forwards::default();
        let (inbox, inbox_rx) = mpsc::unbounded_channel();
        let task = HostTask {
            qt: self.qt.clone(),
            key: key.clone(),
            generation,
            local: key == LOCAL,
            endpoints: endpoints.clone(),
            wake: wake.clone(),
            label: self.label.clone(),
            hub: self.tx.clone(),
            me: inbox.clone(),
            state: None,
            connection: 0,
            theme: self.theme.clone(),
            token: 0,
            decided: None,
            parked: false,
            ready: false,
            switched: false,
            launch,
            launch_error: None,
            launch_done: false,
            opened: opened.clone(),
            forwards: forwards.clone(),
        };
        let task = tokio::spawn(task.run(inbox_rx)).abort_handle();
        self.slots.push(Slot {
            key,
            record,
            label,
            endpoints,
            phase: "connecting",
            missing: false,
            error: String::new(),
            status: Value::Null,
            endpoint: None,
            control: None,
            cache: None,
            generation,
            connection: 0,
            image_ready: false,
            token: 0,
            wake,
            inbox,
            task,
            opened,
            forwards,
        });
        // Local first, then remote hosts by label.
        self.slots.sort_by_key(|s| (!s.local(), s.label.to_lowercase()));
    }

    fn slot(&self, key: &str) -> Option<&Slot> {
        self.slots.iter().find(|s| s.key == key)
    }
    fn slot_mut(&mut self, key: &str) -> Option<&mut Slot> {
        self.slots.iter_mut().find(|s| s.key == key)
    }

    /// Hand a command to a host's task.
    fn send(&self, host: &str, cmd: HostCmd) {
        if let Some(slot) = self.slot(host) {
            slot.send(cmd);
        }
    }

    /// The listed host whose sessions hold a block. Block ids are unique
    /// per server, but one server's state restored on another can repeat
    /// them, so the shown host wins: its panes are the ones on screen.
    fn host_of_block(&self, block: &str) -> Option<String> {
        let holds = |s: &&Slot| s.listed() && s.cache.as_ref().is_some_and(|c| c.blocks.contains_key(block));
        let active = self.slots.iter().find(|s| s.key == self.active).filter(holds);
        active.or_else(|| self.slots.iter().find(holds)).map(|s| s.key.clone())
    }

    /// The host that holds a session.
    fn host_of_session(&self, session: &str) -> Option<String> {
        session_slot(&self.slots, &self.active, "", session).map(|s| s.key.clone())
    }

    /// The host a command with these params is for: the one holding its
    /// session_id, else the shown one.
    fn host_for(&self, params: &Value) -> String {
        params["session_id"].as_str().and_then(|s| self.host_of_session(s)).unwrap_or_else(|| self.active.clone())
    }

    /// Every listed session as (host, session), in sidebar order.
    fn all_sessions(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for slot in self.slots.iter().filter(|s| s.listed()) {
            if let Some(cache) = &slot.cache {
                for id in &cache.order {
                    out.push((slot.key.clone(), id.clone()));
                }
            }
        }
        out
    }

    fn current_of(&self, host: &str) -> String {
        self.slot(host).and_then(|s| s.cache.as_ref()).map(|c| c.current.clone()).unwrap_or_default()
    }

    /// Make `host` the shown one, hiding the old one. Returns the token for
    /// the command that shows something there.
    fn make_active(&mut self, host: &str) -> u64 {
        let token = self.next_token;
        self.next_token += 1;
        if host != self.active {
            let old = self.active.clone();
            if let Some(slot) = self.slot_mut(&old) {
                slot.token = token;
                slot.send(HostCmd::Hide { token });
                if let Some(cache) = slot.cache.as_mut() {
                    cache.current.clear();
                }
            }
            self.active = host.to_string();
            self.dirty.view = true;
            self.dirty.sessions = true;
            self.dirty.blocks = true;
        }
        if let Some(slot) = self.slot_mut(host) {
            slot.token = token;
        }
        token
    }

    fn show(&mut self, host: &str, session: &str) {
        let token = self.make_active(host);
        self.send(host, HostCmd::Show { token, session: session.to_string() });
    }

    /// Show some session when the shown one went away: another on the same
    /// host, else the local server's first, else any host's.
    fn ensure_shown(&mut self) {
        if super::QUICK.get().is_some()
            || (!self.user_switched && super::LINK_LAUNCH.load(std::sync::atomic::Ordering::Relaxed)) {
            return;
        }
        let active = self.active.clone();
        let current_ok = self
            .slot(&active)
            .and_then(|s| s.cache.as_ref())
            .is_some_and(|c| !c.current.is_empty() && c.attached.contains(&c.current));
        if current_ok {
            return;
        }
        let preferred = self.preferred.clone();
        let pick = self.host_of_session(&preferred).map(|h| (h, preferred.clone())).or_else(|| {
            let all = self.all_sessions();
            all.iter().find(|(h, _)| *h == active).or_else(|| all.first()).cloned()
        });
        if let Some((host, session)) = pick {
            self.show(&host, &session);
        }
    }

    fn command(&mut self, cmd: Command) {
        match cmd {
            Command::DropFiles(target, paths) => self.start_drop(target, paths),
            Command::CancelDrop(id) => self.cancel_drop(&id),
            Command::UploadImage { token, target, focus_revision, name, data } => self.upload_image(token, target, focus_revision, name, data),
            Command::Request(id, method, params) => {
                let host = self.host_for(&params);
                self.request(id, &host, method, params);
            }
            Command::RequestHost(id, host, method, params) => self.request(id, &host, method, params),
            Command::Call(method, params) | Command::CallHost(_, method, params) if method == "client.set_label" => {
                self.set_label(params);
            }
            Command::Call(method, params) => {
                let host = self.host_for(&params);
                self.send(&host, HostCmd::Command(Command::Call(method, params)));
            }
            Command::CallHost(host, method, params) => self.send(&host, HostCmd::Command(Command::Call(method, params))),
            Command::ProbeHost(id, address) => self.probe(id, address),
            Command::Quit => {
                self.drops.clear();
                for slot in &self.slots {
                    slot.forwards.close();
                    slot.send(HostCmd::Quit);
                }
            }
            Command::OpenLink(block, url) => {
                // The host whose terminal it is, not necessarily the shown one.
                // A pane no host lists any more (its host was removed) opens
                // nothing: guessing a host could open a remote host's link
                // on this computer.
                match self.host_of_block(&block) {
                    Some(host) => self.send(&host, HostCmd::Command(Command::OpenLink(block, url))),
                    None => {
                        let (url, error) = (QString::from(&url), QString::from("that terminal is gone"));
                        let _ = self.qt.queue(move |ws| ws.link_ready(QString::default(), QString::default(), url, false, error));
                    }
                }
            }
            Command::RetryHost(host) => {
                let target = if host == self.active { status_slot(&self.slots, &host) } else { self.slot(&host) };
                if let Some(slot) = target {
                    slot.wake.notify_one();
                }
            }
            Command::SwitchSession { host, session, window } => {
                let Some(slot) = session_slot(&self.slots, &self.active, &host, &session) else { return };
                let host = slot.key.clone();
                self.user_switched = true;
                self.show(&host, &session);
                if !window.is_empty() {
                    self.send(&host, HostCmd::Command(Command::FocusWindow(session, window)));
                }
            }
            Command::Theme(theme) => {
                self.theme = Some(theme.clone());
                for slot in &self.slots {
                    slot.send(HostCmd::Theme(theme.clone()));
                }
            }
            Command::Action(name, args) => self.action(&name, args),
            Command::Engaged => self.user_switched = true,
            Command::Flush(done) => {
                // Shutdown drains terminal input, not uploads. Rex may already have committed.
                if let Some(image) = &mut self.image { image.live = None; }
                for slot in &self.slots {
                    slot.send(HostCmd::Flush(done.clone()));
                }
            }
            other => {
                // Typing, pasting or clicking into what's shown is choosing it:
                // a remembered session coming up on a slower host doesn't take
                // over afterwards.
                if matches!(
                    other,
                    Command::Key(..) | Command::Write(..) | Command::Paste(..) | Command::PasteTyped(..) | Command::Claim(..)
                ) {
                    self.user_switched = true;
                }
                // Input for a block goes to the host that holds it, which
                // isn't the shown one when it comes in after a switch (a held
                // button's release from the pane being torn down).
                let block = match &other {
                    Command::Key(b, _)
                    | Command::Write(b, _)
                    | Command::WriteBlock(b, _)
                    | Command::Paste(b, _)
                    | Command::PasteTyped(b, _)
                    | Command::BlockEvent(b, _, _)
                    | Command::Resize(b, ..)
                    | Command::FocusBlock(b)
                    | Command::Claim(b) => Some(b.as_str()),
                    _ => None,
                };
                let host = block.and_then(|b| self.host_of_block(b)).unwrap_or_else(|| self.active.clone());
                self.send(&host, HostCmd::Command(other));
            }
        }
    }

    /// Settings' client label: keep it for every future hello, and tell the
    /// servers we're connected to now.
    fn set_label(&mut self, params: Value) {
        let host = self.slots.first().map(|s| s.label.as_str()).unwrap_or_default();
        let label = effective_client_label(params["label"].as_str().unwrap_or_default(), host);
        *self.label.lock().unwrap() = (!label.is_empty()).then(|| label.clone());
        for slot in self.slots.iter().filter(|s| s.control.is_some()) {
            slot.send(HostCmd::Command(Command::Call("client.set_label".into(), json!({"label": label}))));
        }
    }

    fn action(&mut self, name: &str, args: Value) {
        // Any action the user runs (New Session, a split) is using what's
        // shown: a remembered session coming up late doesn't take over.
        self.user_switched = true;
        match name {
            // These move across hosts, so the hub runs them.
            "session.next" | "session.previous" => {
                self.user_switched = true;
                let all = self.all_sessions();
                let active = self.active.clone();
                let current = self.current_of(&active);
                if let Some(pos) = all.iter().position(|(h, s)| *h == active && *s == current) {
                    let n = all.len();
                    let next = if name == "session.next" { (pos + 1) % n } else { (pos + n - 1) % n };
                    if next != pos {
                        let (host, session) = all[next].clone();
                        self.show(&host, &session);
                    }
                }
            }
            "session.new" if args["host"].is_string() => {
                // A new session on a chosen host.
                let host = args["host"].as_str().unwrap_or(LOCAL).to_string();
                if !self.slot(&host).is_some_and(Slot::listed) {
                    return;
                }
                let label = args["label"].as_str().map(str::to_string);
                let token = self.make_active(&host);
                self.send(&host, HostCmd::NewSession { token, label });
            }
            _ => {
                // An action that switches sessions within its host (such as
                // session.new) comes back as a `switched` update.
                let mut host = self.host_for(&args);
                if matches!(name, "pane.close" | "client.close" | "client.tab.close" | "session.close")
                    && super::SESSION_OPTIONS.lock().unwrap().undo_secs > 0
                {
                    self.closes.push(host.clone());
                    if self.closes.len() > 64 {
                        self.closes.remove(0);
                    }
                } else if matches!(name, "client.undo_close" | "session.undo_close") {
                    // Newest first, skipping hosts no longer listed. What
                    // comes back is shown from there (a `switched` update).
                    while let Some(h) = self.closes.pop() {
                        if self.slot(&h).is_some_and(Slot::listed) {
                            host = h;
                            break;
                        }
                    }
                }
                self.send(&host, HostCmd::Command(Command::Action(name.to_string(), args)));
            }
        }
    }

    /// A clipboard reply is terminal input. Like a typed image paste, it
    /// must still address the focused pane after any queued focus moves.
    fn reply_to_clipboard_read(&self, host: &str, params: Value) {
        use base64::Engine;
        let session = params["session"].as_str().unwrap_or_default();
        let block = params["block"].as_str().unwrap_or_default();
        let token = params["connection"].as_str().unwrap_or_default();
        let Some(slot) = pinned_slot(&self.slots, host, session, block, token) else { return };
        let Some(control) = slot.control.clone() else { return };
        let Some(revision) = params["revision"].as_u64() else { return };
        let text = params["text"].as_str().unwrap_or_default();
        if host != self.active || self.current_of(host) != session || text.len() > 720 * 1024 { return; }
        let pid = params["pid"].as_u64();
        let encoded = base64::engine::general_purpose::STANDARD.encode(text);
        let end = if params["bell"] == true { "\x07" } else { "\x1b\\" };
        let (session, block) = (session.to_owned(), block.to_owned());
        let (done, wait) = oneshot::channel();
        slot.send(HostCmd::VerifyImageFocus { connection: slot.connection, session: session.clone(), block: block.clone(), revision, done });
        tokio::spawn(async move {
            if !matches!(tokio::time::timeout(VERIFY_TIMEOUT, wait).await, Ok(Ok(()))) { return; }
            let Ok(view) = control.clone().with_timeout(VERIFY_TIMEOUT)
                .call("session.view", json!({"session_id": session})).await else { return };
            if focused_image_revision(&view, &session, &block) != Some(revision) { return; }
            if let Some(pid) = pid {
                let Ok(process) = control.clone().with_timeout(VERIFY_TIMEOUT)
                    .call("com.superlogical.terminal.process", json!({
                        "session_id": session, "block_id": block, "args": {}
                    })).await else { return };
                if process["foreground"]["pid"].as_u64() != Some(pid) { return; }
            }
            control.send("com.superlogical.terminal.write", json!({
                "session_id":session, "block_id":block,
                "args":{"data":format!("\x1b]52;c;{encoded}{end}")}
            }));
        });
    }

    fn request(&self, id: String, host: &str, method: String, params: Value) {
        if method == "little_arms.devices" {
            self.devices_request(id, host, params);
            return;
        }
        if method == "little_arms.clipboard_reply" {
            return self.reply_to_clipboard_read(host, params);
        }
        // Local operations share the QML request/reply path, but never go on
        // the wire. The palette can list listeners even without a current tab.
        if method == "little_arms.forwards" {
            let mut rows = Vec::new();
            for slot in &self.slots {
                for (id, target, listener) in slot.forwards.list() {
                    rows.push(json!({"host":slot.key, "connection":connection_token(slot.generation, slot.connection),
                                    "id":id, "target":target, "listener":listener}));
                }
            }
            rows.sort_by_key(|r| (r["host"].to_string(), r["target"].to_string()));
            let _ = self.qt.queue(move |ws| ws.reply(QString::from(&id), true, QString::from(&json!(rows).to_string())));
            return;
        }
        if matches!(method.as_str(), "little_arms.open" | "little_arms.stop_forward") {
            let slot = self.slot(host).filter(|s| s.phase == "online"
                && params["connection"] == connection_token(s.generation, s.connection));
            let connection = slot.and_then(|s| Some((s.forwards.clone(), s.endpoint.as_ref()?.address(), s.local_files(), s.control.clone()?)));
            let qt = self.qt.clone();
            tokio::spawn(async move {
                let result = match connection {
                    Some((forwards, _, _, _)) if method == "little_arms.stop_forward" => {
                        forwards.stop(params["id"].as_str().unwrap_or_default());
                        Ok(Value::Null)
                    }
                    Some((forwards, server, local, control)) if !control.is_closed() => {
                        super::forward::prepare(forwards, server, local, params).await
                    }
                    _ => Err("The host connection changed.".into()),
                };
                let ok = result.is_ok();
                let json = result.unwrap_or_else(|error| json!({"error":error}));
                let _ = qt.queue(move |ws| ws.reply(QString::from(&id), ok, QString::from(&json.to_string())));
            });
            return;
        }
        let qt = self.qt.clone();
        let control = self.slot(host).and_then(|s| s.control.clone()).filter(|c| !c.is_closed());
        tokio::spawn(async move {
            let (ok, result) = match control {
                Some(control) => match control.call(&method, params).await {
                    Ok(v) => (true, v.to_string()),
                    Err(e) => (false, json!({"error": e.to_string()}).to_string()),
                },
                None => (false, json!({"error": "not connected"}).to_string()),
            };
            let id = QString::from(&id);
            let result = QString::from(&result);
            let _ = qt.queue(move |ws| ws.reply(id, ok, result));
        });
    }

    fn probe(&self, id: String, address: String) {
        let qt = self.qt.clone();
        let info = client_info(&self.label);
        tokio::spawn(async move {
            let result = async {
                let endpoints = Endpoint::parse(&address)?;
                let mut last = rex_client::Error::Protocol("no addresses".into());
                for endpoint in endpoints {
                    let attempt = async {
                        let (control, _w, _events) = handshake(&qt, &endpoint, info.clone()).await?;
                        // Closed however this ends, timeout included.
                        let _guard = CloseUnlessKept(Some(control.clone()));
                        control.call("server.status", json!({})).await
                    };
                    let timeout = if matches!(endpoint, Endpoint::Ssh { .. }) { 240 } else { 15 };
                    match tokio::time::timeout(Duration::from_secs(timeout), attempt).await {
                        Ok(Ok(status)) => return Ok(json!({"endpoint": endpoint.display(), "status": status})),
                        Ok(Err(e @ rex_client::Error::SshApproval(_))) => return Err(e),
                        Ok(Err(e)) => last = e,
                        Err(_) => last = rex_client::Error::Protocol(format!("timed out reaching {}", endpoint.display())),
                    }
                }
                Err(last)
            }
            .await;
            let (ok, value) = match result {
                Ok(v) => (true, v),
                Err(e) => (false, json!({"error": e.to_string()})),
            };
            let id = QString::from(&id);
            let value = QString::from(&value.to_string());
            let _ = qt.queue(move |ws| ws.reply(id, ok, value));
        });
    }

    fn host_msg(&mut self, msg: HostMsg) {
        let current = |key: &str, generation: u64, hub: &Hub| hub.slot(key).is_some_and(|s| s.generation == generation);
        match msg {
            HostMsg::Ready { key, generation, control, endpoint, status } => {
                if current(&key, generation, self) {
                    // The hello carried the label as it was when the
                    // connection started; it may have changed since. Through
                    // the host's queue, behind any edit still waiting there.
                    let label = self.label.lock().unwrap().clone().unwrap_or_default();
                    if let Some(slot) = self.slot(&key) {
                        slot.send(HostCmd::Command(Command::Call("client.set_label".into(), json!({"label": label}))));
                    }
                    self.ready(&key, control, endpoint, status);
                }
            }
            HostMsg::Update { key, generation, update } => {
                if current(&key, generation, self) {
                    self.update(&key, *update);
                }
            }
            HostMsg::Lost { key, generation, error } => {
                if !current(&key, generation, self) {
                    return;
                }
                if let Some(slot) = self.slot_mut(&key) {
                    slot.control = None;
                    slot.forwards.clear();
                    slot.image_ready = false;
                    // Lost before it heard it was parked; it's idle now.
                    if !slot.parked() {
                        slot.phase = "reconnecting";
                        slot.error = error;
                    }
                }
                self.publish_hosts();
                self.dirty.sessions = true;
            }
            HostMsg::Failed { key, generation, error, missing, offer_retry } => {
                if !current(&key, generation, self) {
                    return;
                }
                if offer_retry {
                    let (host, message) = (QString::from(&key), QString::from(&error));
                    let _ = self.qt.queue(move |ws| ws.ssh_retry(host, message));
                }
                if let Some(slot) = self.slot_mut(&key) {
                    // A host we had keeps "reconnecting"; one we never reached is offline.
                    if slot.phase != "reconnecting" {
                        slot.phase = "offline";
                    }
                    slot.missing = missing;
                    slot.error = error;
                }
                self.publish_hosts();
            }
            HostMsg::Tailscale { key, generation, status } => {
                if !current(&key, generation, self) {
                    return;
                }
                if let Some(slot) = self.slot_mut(&key) {
                    slot.status["tailscale"] = status;
                }
                self.publish_hosts();
            }
            HostMsg::HostsChanged => self.sync_hosts(),
            HostMsg::HostList(hosts) => self.apply_hosts(hosts),
            HostMsg::CloseHistory { key, close: true } => {
                self.closes.push(key);
                if self.closes.len() > 64 {
                    self.closes.remove(0);
                }
            }
            HostMsg::CloseHistory { key, close: false } => {
                if let Some(i) = self.closes.iter().rposition(|h| *h == key) {
                    self.closes.remove(i);
                }
            }
            HostMsg::Perform { key, request } => {
                let key = QString::from(&key);
                let request = QString::from(&request.to_string());
                let _ = self.qt.queue(move |ws| ws.perform_requested(key, request));
            }
            HostMsg::Clipboard { block, text } => {
                let (block, text) = (QString::from(&block), QString::from(&text));
                let _ = self.qt.queue(move |ws| ws.clipboard_written(block, text));
            }
            HostMsg::Link { key, url, original, forwarded, error } => {
                let (key, url, original, error) =
                    (QString::from(&key), QString::from(&url), QString::from(&original), QString::from(&error));
                let _ = self.qt.queue(move |ws| ws.link_ready(key, url, original, forwarded, error));
            }
            HostMsg::DropProgress(batch, item, percent) => self.drop_progress(batch, item, percent),
            HostMsg::DropFinished(batch, result) => self.drop_finished(batch, result),
            HostMsg::ImageFinished(result) => {
                self.invalidate_image_target();
                let Some(image) = self.image.take() else { return };
                let (state, message) = match result {
                    Ok(()) if image.live.is_some() => ("success", "Image uploaded to the terminal."),
                    Err(rex_client::UploadError::Known(message)) => ("error", message),
                    _ => ("uncertain", "May already be pasted. Check the terminal before retrying."),
                };
                self.image_status(&image.token, state, message);
            }
        }
    }

    fn ready(&mut self, key: &str, control: Control, endpoint: Endpoint, status: Value) {
        let local_host_id = self.slot(LOCAL).map(|s| s.status["host_id"].clone()).unwrap_or(Value::Null);
        // Two saved hosts can lead to the same server; list its sessions once.
        let duplicate_of = self
            .slots
            .iter()
            .find(|s| s.key != key && !s.local() && s.listed() && !status["host_id"].is_null() && s.status["host_id"] == status["host_id"])
            .map(|s| s.label.clone());
        let Some(slot) = self.slot_mut(key) else { return };
        let old_host_id = slot.status["host_id"].clone();
        slot.status = status;
        slot.connection = slot.connection.checked_add(1).expect("connection generation exhausted");
        slot.image_ready = false;
        slot.missing = false;
        slot.error.clear();
        slot.endpoint = Some(endpoint);
        // A saved host whose address leads back to this machine.
        let this_computer = !slot.local() && !local_host_id.is_null() && slot.status["host_id"] == local_host_id;
        if this_computer || duplicate_of.is_some() {
            slot.phase = if this_computer { "this_computer" } else { "duplicate" };
            slot.error = duplicate_of.unwrap_or_default();
            slot.cache = None;
            slot.control = None;
            slot.send(HostCmd::Park);
            self.dirty.view = true;
            self.dirty.blocks = true;
            self.publish_hosts();
            self.publish_sessions();
            return;
        }
        slot.control = Some(control);
        // Reconnected to a different server: a host parked as a copy of the
        // old one may not be a copy any more.
        let moved = !old_host_id.is_null() && old_host_id != slot.status["host_id"];
        slot.phase = "online";
        slot.cache.get_or_insert_with(Cache::default);
        slot.send(HostCmd::Activate);
        // The host keeps its last state on screen until its first update.
        self.publish_hosts();
        self.dirty.sessions = true;
        if moved {
            self.retry_parked();
        }
    }

    /// Have every parked host connect again and see whether it's still a
    /// copy of another one.
    fn retry_parked(&self) {
        for slot in self.slots.iter().filter(|s| s.parked()) {
            slot.wake.notify_one();
        }
    }

    fn update(&mut self, key: &str, update: Update) {
        if update.launch_done || update.launch_error.is_some() {
            let err = update.launch_error.map(|e| QString::from(&e));
            let done = update.launch_done;
            let _ = self.qt.queue(move |mut ws| {
                if let Some(msg) = err {
                    ws.as_mut().set_launch_error(msg);
                }
                if done {
                    ws.as_mut().set_launch_pending(false);
                }
            });
        }
        let active = self.active.clone();
        let Some(slot) = self.slot_mut(key) else { return };
        // Shows and hides it hasn't caught up with yet make its idea of what's
        // shown stale; the rest still holds.
        let fresh = update.token == slot.token;
        let connection = (slot.generation, slot.connection);
        let Some(cache) = slot.cache.as_mut() else { return };
        let mut dirty = Dirty::default();
        let was_current = cache.current.clone();
        cache.attached = update.attached;
        if let Some(blocks) = update.blocks {
            cache.blocks = blocks;
            dirty.blocks = true;
        }
        if let Some((order, sessions)) = update.sessions {
            cache.order = order;
            cache.sessions = sessions;
            dirty.sessions = true;
        }
        if fresh {
            cache.current = update.current;
            if let Some(view) = update.view {
                cache.view = view;
                cache.view_session = cache.current.clone();
                cache.view_connection = Some(connection);
                dirty.view = key == active;
            }
            if cache.current != was_current && key == active {
                dirty.view = true;
                dirty.sessions = true;
            }
        }
        let now_current = cache.current.clone();
        self.dirty.view |= dirty.view;
        self.dirty.blocks |= dirty.blocks;
        self.dirty.sessions |= dirty.sessions;

        if update.ready {
            if let Some(slot) = self.slot_mut(key) {
                slot.image_ready = true;
            }
            self.after_ready(key);
        } else if fresh && key == active && !was_current.is_empty() && now_current.is_empty() {
            self.ensure_shown();
        }
        if fresh && update.switched && key != self.active && !now_current.is_empty() {
            self.show(key, &now_current);
        }
    }

    /// A host's first update after connecting: show something if nothing
    /// is, or the remembered session if it lives here.
    fn after_ready(&mut self, key: &str) {
        if key == self.active {
            if self.current_of(key).is_empty() {
                self.ensure_shown();
            }
        } else {
            let active = self.active.clone();
            let active_listed = self.slot(&active).is_some_and(|s| s.listed());
            if !active_listed {
                // Nothing was shown yet (the local server isn't up): show this host.
                self.ensure_shown();
            } else if !self.user_switched && self.host_of_session(&self.preferred.clone()).as_deref() == Some(key) {
                // The remembered session lives on a host that came up after
                // the local one; show it unless the user has moved on.
                let preferred = self.preferred.clone();
                self.show(key, &preferred);
            }
        }
        if key == LOCAL {
            self.sync_hosts();
        }
        self.publish_hosts();
    }

    /// Ask the local server for its host list; the answer comes back as
    /// `HostList`.
    fn sync_hosts(&self) {
        let Some(control) = self.slot(LOCAL).and_then(|s| s.control.clone()) else { return };
        let tx = self.tx.clone();
        tokio::spawn(async move {
            match control.call("hosts.list", json!({})).await {
                Ok(list) => {
                    let _ = tx.send(HostMsg::HostList(list["hosts"].as_array().cloned().unwrap_or_default()));
                }
                Err(e) => eprintln!("little-arms: hosts.list: {e}"),
            }
        });
    }

    /// Match the slots to the local server's host list.
    fn apply_hosts(&mut self, hosts: Vec<Value>) {
        let mut seen = HashSet::new();
        let mut changed = false;
        for host in hosts {
            let Some(id) = host["id"].as_str().map(str::to_string) else { continue };
            if id == LOCAL {
                continue;
            }
            // A Quick Terminal must not open unrelated SSH sessions or
            // prompt for approval on hosts it will never display.
            if super::QUICK.get().is_some_and(|(selected, _)| selected != &id) {
                continue;
            }
            seen.insert(id.clone());
            let label = host["label"].as_str().unwrap_or_default().to_string();
            let endpoints: Vec<String> = host["endpoints"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|e| e.as_str().map(str::to_string))
                .collect();
            match self.slot_mut(&id) {
                Some(slot) if slot.endpoints == endpoints => {
                    changed |= slot.record != host;
                    slot.label = label;
                    slot.record = host;
                }
                Some(_) => {
                    // The address changed: start over with a new connection.
                    changed = true;
                    self.drop_slot(&id);
                    self.add_slot(id, host, label, endpoints);
                }
                None => {
                    changed = true;
                    self.add_slot(id, host, label, endpoints);
                }
            }
        }
        if let Some((host, _)) = super::QUICK.get()
            && host != LOCAL && !seen.contains(host)
        {
            let _ = self.qt.queue(|ws| ws.set_launch_error(QString::from(
                "The Quick Terminal host is no longer saved. Choose a host in Settings → Interface."
            )));
        }
        let gone: Vec<String> =
            self.slots.iter().filter(|s| !s.local() && !seen.contains(&s.key)).map(|s| s.key.clone()).collect();
        changed |= !gone.is_empty();
        for key in gone {
            self.drop_slot(&key);
        }
        if changed {
            // A removed or edited host may have been the one a parked host
            // copied.
            self.retry_parked();
        }
        self.slots.sort_by_key(|s| (!s.local(), s.label.to_lowercase()));
        self.publish_hosts();
        self.dirty.sessions = true;
        self.dirty.blocks = true;
    }

    fn drop_slot(&mut self, key: &str) {
        let Some(pos) = self.slots.iter().position(|s| s.key == key) else { return };
        // Dropping the slot stops its task, which stops its streams.
        let slot = self.slots.remove(pos);
        // A saved upload must not keep this removed connection usable.
        if let Some(control) = &slot.control {
            control.close();
        }
        slot.forwards.close();
        // Free the host's emulators: every block it opened a stream for and
        // every block it published, unless another host lists the same
        // blocks (the same server reached two ways). Marking it torn down
        // first stops the task opening another stream meanwhile.
        let mut mine: HashSet<String> = {
            let mut opened = slot.opened.lock().unwrap();
            opened.torn_down = true;
            std::mem::take(&mut opened.blocks)
        };
        if let Some(cache) = &slot.cache {
            mine.extend(cache.blocks.keys().cloned());
        }
        let elsewhere: HashSet<&String> =
            self.slots.iter().filter_map(|s| s.cache.as_ref()).flat_map(|c| c.blocks.keys()).collect();
        for block in mine.iter().filter(|b| !elsewhere.contains(b)) {
            super::release_terminal(block);
        }
        drop(slot);
        if self.active == key {
            self.active = LOCAL.into();
            self.dirty.view = true;
            self.ensure_shown();
        }
    }

    // Publishing. Hosts send only what changed; the hub merges and sends
    // only what's dirty, so typing doesn't re-serialize every view.

    fn publish_dirty(&mut self) {
        let dirty = std::mem::take(&mut self.dirty);
        if dirty.view {
            self.publish_view();
        }
        if dirty.blocks {
            self.publish_blocks();
        }
        if dirty.sessions {
            self.publish_sessions();
        }
        self.publish_status();
    }

    fn publish_all(&mut self) {
        self.publish_view();
        self.publish_blocks();
        self.publish_sessions();
        self.publish_hosts();
        self.publish_status();
    }

    fn publish_status(&mut self) {
        let phase = status_slot(&self.slots, &self.active).map(|s| (s.phase, s.missing, s.error.clone()));
        let status = match phase {
            Some(("online", _, _)) => "connected".to_string(),
            Some(("reconnecting", _, _)) => "reconnecting".to_string(),
            Some(("duplicate" | "this_computer", _, _)) => "error: Choose a different Quick Terminal host in Settings.".to_string(),
            Some(("offline", true, _)) => "missing_server".to_string(),
            Some(("offline", false, e)) if !e.is_empty() => format!("error: {e}"),
            _ => "connecting".to_string(),
        };
        if status == self.published_status {
            return;
        }
        self.published_status = status.clone();
        let label = self.slot(&self.active).map(|s| s.label.clone()).unwrap_or_default();
        let (status, label) = (QString::from(&status), QString::from(&label));
        let _ = self.qt.queue(move |mut ws| {
            ws.as_mut().set_host_label(label);
            ws.set_status(status);
        });
    }

    fn publish_view(&mut self) {
        let active = self.active.clone();
        let (view, session, connection) = self
            .slot(&active)
            .and_then(|s| s.cache.as_ref())
            .and_then(Cache::displayed_view)
            .map(|(view, session, connection)| (view.to_string(), session.to_string(), connection))
            .unwrap_or_else(|| ("null".into(), String::new(), String::new()));
        let label = self.slot(&active).map(|s| s.label.clone()).unwrap_or_default();
        let (view, session, key, connection, label) = (QString::from(&view), QString::from(&session),
            QString::from(&active), QString::from(&connection), QString::from(&label));
        let _ = self.qt.queue(move |mut ws| {
            // Set the whole snapshot before any QML change handler can observe it.
            let mut rust = ws.as_mut().rust_mut();
            let changed = (rust.host_key != key, rust.host_connection != connection,
                rust.session_id != session, rust.view_json != view, rust.host_label != label);
            rust.host_key = key;
            rust.host_connection = connection;
            rust.session_id = session;
            rust.view_json = view;
            rust.host_label = label;
            if changed.0 { ws.as_mut().host_key_changed(); }
            if changed.1 { ws.as_mut().host_connection_changed(); }
            if changed.2 { ws.as_mut().session_id_changed(); }
            if changed.3 { ws.as_mut().view_json_changed(); }
            if changed.4 { ws.as_mut().host_label_changed(); }
        });
    }

    fn publish_blocks(&mut self) {
        let mut all = Map::new();
        for slot in &self.slots {
            if let Some(cache) = &slot.cache {
                for (id, info) in &cache.blocks {
                    if slot.key != self.active && all.contains_key(id) { continue; }
                    let mut info = info.clone();
                    info["host"] = json!(slot.key);
                    all.insert(id.clone(), info);
                }
            }
        }
        let blocks = QString::from(&Value::Object(all).to_string());
        let _ = self.qt.queue(move |ws| ws.set_blocks_json(blocks));
    }

    /// Every session on every host, each tagged with its host.
    fn publish_sessions(&mut self) {
        let mut sessions = Vec::new();
        for slot in self.slots.iter().filter(|s| s.listed()) {
            let cache = slot.cache.as_ref().unwrap();
            for s in &cache.sessions {
                let mut s = s.clone();
                s["host"] = json!(slot.key);
                s["host_label"] = json!(slot.label);
                s["host_local"] = json!(slot.local());
                s["host_online"] = json!(slot.phase == "online");
                sessions.push(s);
            }
        }
        let sessions = QString::from(&Value::Array(sessions).to_string());
        let _ = self.qt.queue(move |ws| ws.set_sessions_json(sessions));
    }

    fn publish_hosts(&mut self) {
        let hosts: Vec<Value> = self
            .slots
            .iter()
            .map(|slot| {
                json!({
                    "key": slot.key,
                    "connection": connection_token(slot.generation, slot.connection),
                    "id": if slot.local() { Value::Null } else { json!(slot.key) },
                    "label": slot.label,
                    "local": slot.local(),
                    "local_files": slot.local_files(),
                    "endpoints": slot.endpoints,
                    "icon": slot.record["icon"],
                    "source": slot.record["source"],
                    "record": slot.record,
                    "state": slot.phase,
                    "missing": slot.missing,
                    "error": slot.error,
                    "endpoint": slot.endpoint.as_ref().map(Endpoint::display),
                    "status": slot.status,
                    "session_count": slot.cache.as_ref().map(|c| c.order.len()).unwrap_or(0),
                })
            })
            .collect();
        let hosts = QString::from(&Value::Array(hosts).to_string());
        let _ = self.qt.queue(move |ws| ws.set_hosts_json(hosts));
    }
}

#[cfg(test)]
mod image_tests {
    use super::*;
    use super::super::TERMINAL;

    #[test]
    fn switching_sessions_hides_the_old_view_until_the_new_one_arrives() {
        let mut cache = Cache {
            current: "session".into(), view_session: "session".into(), view: "{}".into(),
            view_connection: Some((7, 3)), ..Cache::default()
        };
        assert!(cache.displayed_view().is_some());
        cache.current = "other-session".into();
        assert!(cache.displayed_view().is_none());
    }

    fn paste_test_slot(key: &str, generation: u64) -> Slot {
        let mut cache = Cache::default();
        cache.attached.insert("session".into());
        cache.blocks.insert("block".into(), json!({}));
        cache.sessions.push(json!({"session_id": "session", "windows": [{"block_ids": ["block"]}]}));
        let (inbox, _) = mpsc::unbounded_channel();
        Slot {
            key: key.into(), record: Value::Null, label: key.into(), endpoints: Vec::new(), phase: "online",
            missing: false, error: String::new(), status: Value::Null, endpoint: None, control: None,
            cache: Some(cache), opened: SharedOpened::default(), forwards: Forwards::default(), generation,
            connection: 1, image_ready: true, token: 0, wake: Arc::new(Notify::new()), inbox,
            task: tokio::spawn(std::future::pending::<()>()).abort_handle(),
        }
    }

    #[tokio::test]
    async fn a_session_link_keeps_its_host_even_when_the_same_session_is_already_open_elsewhere() {
        let mut slots = vec![paste_test_slot("host-a", 7), paste_test_slot("host-b", 8)];
        assert_eq!(session_slot(&slots, "host-a", "host-b", "session").unwrap().key, "host-b");
        assert_eq!(session_slot(&slots, "host-b", "", "session").unwrap().key, "host-b");
        slots[1].cache.as_mut().unwrap().attached.clear();
        assert!(session_slot(&slots, "host-a", "host-b", "session").is_none());
        assert!(session_slot(&slots, "host-a", "gone", "session").is_none());
    }

    #[tokio::test]
    async fn saved_host_startup_reports_local_failure_until_the_host_list_arrives() {
        let mut slots = vec![paste_test_slot(LOCAL, 1)];
        assert!(status_slot(&slots, "remote").is_none());
        slots[0].phase = "offline";
        slots[0].missing = true;
        assert!(status_slot(&slots, "remote").unwrap().missing);
        slots[0].missing = false;
        slots[0].error = "connection refused".into();
        assert_eq!(status_slot(&slots, "remote").unwrap().error, "connection refused");
        slots.push(paste_test_slot("remote", 2));
        assert_eq!(status_slot(&slots, "remote").unwrap().phase, "online");
    }

    #[tokio::test]
    async fn pinned_image_routes_only_to_original_host_with_reused_ids() {
        let mut slots = vec![paste_test_slot("host-b", 8), paste_test_slot("host-a", 7)];
        let token = connection_token(7, 1);
        let target = || pinned_slot(&slots, "host-a", "session", "block", &token).map(|s| s.key.as_str());
        // The first/shown host has identical IDs, but never wins the lookup.
        assert_eq!(target(), Some("host-a"));
        assert!(pinned_slot(&slots, "missing", "session", "block", &token).is_none());
        assert!(pinned_slot(&slots, "host-a", "other", "block", &token).is_none());
        assert!(pinned_slot(&slots, "host-a", "session", "other", &token).is_none());
        slots.swap(0, 1);
        assert_eq!(pinned_slot(&slots, "host-a", "session", "block", &token).unwrap().key, "host-a");
        slots[0].connection += 1;
        assert!(pinned_slot(&slots, "host-a", "session", "block", &token).is_none());
        slots[0].connection = 1;
        slots[0].generation += 1; // same host key and IDs after a slot is replaced
        assert!(pinned_slot(&slots, "host-a", "session", "block", &token).is_none());
    }

    #[test]
    fn typed_image_requires_the_active_window_focus_but_explicit_paste_does_not() {
        let mut view = json!({"session_id": "s", "revision": 7, "active_window_id": "first", "windows": [
            {"window_id": "first", "focused_block_id": "a", "layers": [{"blocks": [
                {"block_id": "a", "creator_name": TERMINAL},
                {"block_id": "b", "creator_name": TERMINAL}]}]},
            {"window_id": "second", "focused_block_id": "b", "layers": [{"blocks": [
                {"block_id": "c", "creator_name": TERMINAL}]}]}
        ]});
        let captured = focused_image_revision(&view, "s", "a").unwrap();
        assert_eq!(captured, 7);
        assert_eq!(focused_image_revision(&view, "other", "a"), None);
        assert_eq!(focused_image_revision(&view, "s", "b"), None);
        assert!(image_view_matches(&view, "a", true));
        assert!(!image_view_matches(&view, "b", true));
        assert!(image_view_matches(&view, "b", false));
        assert!(!image_view_matches(&view, "missing", false));
        view["active_window_id"] = json!("second");
        assert!(!image_view_matches(&view, "b", true)); // Malformed focus names a pane in another window.
        assert!(!image_view_matches(&view, "a", true));
        assert!(image_view_matches(&view, "a", false));
        view["active_window_id"] = Value::Null;
        assert!(!image_view_matches(&view, "a", true));
        view["active_window_id"] = json!("first"); // Focus is back, but this isn't the admission view.
        view["revision"] = json!(9);
        assert_ne!(focused_image_revision(&view, "s", "a"), Some(captured));
        view["revision"] = Value::Null;
        assert_eq!(focused_image_revision(&view, "s", "a"), None);
    }

    #[test]
    fn target_must_be_a_known_block_in_the_exact_attached_session() {
        let mut cache = Cache::default();
        cache.attached.extend(["session-a".into(), "session-b".into()]);
        cache.blocks.insert("pane-a".into(), json!({}));
        cache.blocks.insert("pane-b".into(), json!({}));
        cache.sessions = vec![
            json!({"session_id": "session-a", "windows": [{"block_ids": ["pane-a"]}]}),
            json!({"session_id": "session-b", "windows": [{"block_ids": ["pane-b"]}]}),
        ];
        assert!(cache.has_terminal("session-a", "pane-a"));
        assert!(!cache.has_terminal("session-a", "pane-b"));
        assert!(!cache.has_terminal("session-b", "pane-a"));
        assert!(!cache.has_terminal("missing", "pane-a"));
        cache.blocks.remove("pane-a");
        assert!(!cache.has_terminal("session-a", "pane-a"));
        cache.attached.remove("session-b");
        assert!(!cache.has_terminal("session-b", "pane-b"));
    }
}
