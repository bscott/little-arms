use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_tungstenite::tungstenite::Message;

use crate::{Endpoint, Error, Result};

/// The control API revision this client is written against.
pub const API_REVISION: u32 = 23;

/// What we tell the server about ourselves in `hello`.
#[derive(Debug, Clone, Serialize)]
pub struct ClientInfo {
    pub kind: String,
    pub platform: String,
    pub name: String,
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Welcome {
    pub protocol: String,
    #[serde(default)]
    pub api_revision: u32,
    /// Highest revision supported by the server, even if we requested an older one.
    #[serde(default)]
    pub api_server_revision: u32,
    #[serde(default)]
    pub client: Option<Value>,
}

/// A server event: `type` and `payload` from inside the event envelope.
#[derive(Debug, Clone)]
pub struct Event {
    pub seq: u64,
    pub kind: String,
    pub payload: Value,
}

/// How long a call waits for its response before giving up.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(20);
/// How often we ping the server, and how long a silent connection lives.
const PING_INTERVAL: Duration = Duration::from_secs(15);
const IDLE_TIMEOUT: Duration = Duration::from_secs(45);
/// How long a closing connection waits for its close frame to go out.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

type Reply = oneshot::Sender<Result<(u64, Value)>>;
type ReplyRx = oneshot::Receiver<Result<(u64, Value)>>;

/// Calls waiting for a response. Once `closed` is set nothing new goes in,
/// so a call can't wait on a connection that has already died.
#[derive(Default)]
struct PendingCalls {
    calls: HashMap<String, (String, Reply)>,
    closed: bool,
}

type Pending = Arc<Mutex<PendingCalls>>;

/// Mark the connection dead and fail every call still waiting on it.
fn close_pending(pending: &Pending) {
    let drained: Vec<_> = {
        let mut p = pending.lock().unwrap();
        p.closed = true;
        p.calls.drain().collect()
    };
    for (_, (_, reply)) in drained {
        let _ = reply.send(Err(Error::Closed));
    }
}

/// Why the connection is stopping, if it is. The first reason sticks.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stop {
    Running,
    /// `close()`: the writer sends what's already queued, then hangs up.
    Graceful,
    /// The reader or writer failed: callers have been failed, so nothing
    /// queued is sent.
    Failed,
}

/// Stop taking requests and tell the writer to send the ones already taken,
/// then hang up. Under the pending lock, which `enqueue` holds while it
/// queues, so every request is either queued before this or refused.
fn close_gracefully(pending: &Pending, stop: &watch::Sender<Stop>) {
    let mut p = pending.lock().unwrap();
    p.closed = true;
    stop_with(stop, Stop::Graceful);
}

/// Move `stop` from Running to `reason`; a later reason doesn't replace it.
fn stop_with(stop: &watch::Sender<Stop>, reason: Stop) {
    stop.send_if_modified(|s| {
        let first = *s == Stop::Running;
        if first {
            *s = reason;
        }
        first
    });
}

/// See [`Control::hangup`].
#[derive(Clone)]
pub struct Hangup {
    pending: Pending,
    stop: Arc<watch::Sender<Stop>>,
    written: Arc<std::sync::atomic::AtomicBool>,
}

impl Hangup {
    /// Close the connection, as [`Control::close`] does.
    pub fn close(&self) {
        close_gracefully(&self.pending, &self.stop);
    }

    /// Whether the writer has finished, close frame attempt included. Set
    /// by the writer itself, so it stays false until then even after every
    /// `Control` is dropped.
    pub fn is_hung_up(&self) -> bool {
        self.written.load(Ordering::SeqCst)
    }
}

/// A `rex.control.v1` connection. Cheap to clone; every clone shares the
/// one WebSocket.
#[derive(Clone)]
pub struct Control {
    server_revision: u32,
    out: mpsc::UnboundedSender<Message>,
    pending: Pending,
    next_id: Arc<AtomicU64>,
    timeout: Duration,
    stop: Arc<watch::Sender<Stop>>,
    written: Arc<std::sync::atomic::AtomicBool>,
}

impl Control {
    /// Connect over a Unix socket, say hello, and start reading. Events
    /// arrive on the returned receiver in `seq` order.
    pub async fn connect_unix(
        socket: &Path,
        info: ClientInfo,
    ) -> Result<(Control, Welcome, mpsc::UnboundedReceiver<Event>)> {
        Self::connect(&Endpoint::Unix(socket.to_path_buf()), info).await
    }

    /// Connect to a server at `endpoint`, say hello, and start reading.
    pub async fn connect(
        endpoint: &Endpoint,
        info: ClientInfo,
    ) -> Result<(Control, Welcome, mpsc::UnboundedReceiver<Event>)> {
        Self::connect_with_auth(endpoint, info, None).await
    }

    /// A desktop client may provide a single interactive OpenSSH attempt.
    pub async fn connect_with_auth(
        endpoint: &Endpoint, info: ClientInfo, auth: Option<crate::SshAuth>,
    ) -> Result<(Control, Welcome, mpsc::UnboundedReceiver<Event>)> {
        Self::hello(endpoint, info, API_REVISION, auth).await
    }

    /// Open a separate connection for methods requiring a newer revision.
    /// This leaves the workspace's calls and event stream at API_REVISION.
    pub async fn connect_at_revision(
        endpoint: &Endpoint, info: ClientInfo, revision: u32,
    ) -> Result<(Control, Welcome, mpsc::UnboundedReceiver<Event>)> {
        Self::hello(endpoint, info, revision, None).await
    }

    async fn hello(
        endpoint: &Endpoint, info: ClientInfo, revision: u32, auth: Option<crate::SshAuth>,
    ) -> Result<(Control, Welcome, mpsc::UnboundedReceiver<Event>)> {
        let ws = endpoint.websocket_with_auth("/api/control", "rex.control.v1", auth).await?;
        let (mut sink, mut source) = ws.split();

        let hello = json!({
            "type": "hello",
            "api_revision": revision,
            "client": info,
        });
        sink.send(Message::text(hello.to_string())).await?;

        let welcome: Welcome = loop {
            match source.next().await {
                Some(Ok(Message::Text(text))) => {
                    let v: Value = serde_json::from_str(&text)?;
                    if v["type"] != "welcome" {
                        return Err(Error::Protocol(format!("expected welcome, got {}", v["type"])));
                    }
                    break serde_json::from_value(v)?;
                }
                Some(Ok(Message::Close(frame))) => {
                    return Err(Error::Protocol(format!("closed before welcome: {frame:?}")));
                }
                Some(Ok(_)) => continue,
                Some(Err(e)) => return Err(e.into()),
                None => return Err(Error::Closed),
            }
        };
        if welcome.protocol != "rex.control.v1" {
            return Err(Error::Protocol(format!("unexpected protocol {}", welcome.protocol)));
        }

        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Message>();
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let pending: Pending = Arc::default();

        // The reader and writer stop together: when either ends, `stop`
        // tells the other, and every pending call fails at once.
        let (stop_tx, stop_rx) = watch::channel(Stop::Running);
        let stop_tx = Arc::new(stop_tx);

        // Writer: everything outbound goes through one task so sends never
        // interleave. It also pings, so a server that goes quiet is noticed.
        let writer_stop = stop_tx.clone();
        let mut writer_stopped = stop_rx.clone();
        let written = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer_written = written.clone();
        tokio::spawn(async move {
            let mut ping = tokio::time::interval(PING_INTERVAL);
            ping.tick().await;
            // Set when the stop is first seen: the in-flight send, the
            // queue and the close frame all finish by this one deadline.
            let mut deadline: Option<tokio::time::Instant> = None;
            let mut sent_ok = true;
            // A request taken off the queue just as the stop came: sent with
            // the rest on a graceful close, dropped on a failure.
            let mut carried: Option<Message> = None;
            loop {
                if *writer_stopped.borrow() != Stop::Running {
                    break;
                }
                let msg = tokio::select! {
                    msg = out_rx.recv() => match msg {
                        Some(msg) => msg,
                        None => break,
                    },
                    _ = ping.tick() => Message::Ping(Vec::new().into()),
                    _ = writer_stopped.changed() => break,
                };
                if *writer_stopped.borrow() != Stop::Running {
                    carried = Some(msg);
                    break;
                }
                // A server that stops reading can hold a send forever. Once
                // told to stop, the send in flight gets until the deadline.
                let mut send = std::pin::pin!(sink.send(msg));
                let sent = tokio::select! {
                    sent = &mut send => sent.is_ok(),
                    _ = writer_stopped.changed() => {
                        let until = *deadline.get_or_insert_with(|| tokio::time::Instant::now() + CLOSE_TIMEOUT);
                        matches!(tokio::time::timeout_at(until, &mut send).await, Ok(Ok(())))
                    }
                };
                if !sent {
                    sent_ok = false;
                    break;
                }
            }
            stop_with(&writer_stop, Stop::Failed);
            let until = *deadline.get_or_insert_with(|| tokio::time::Instant::now() + CLOSE_TIMEOUT);
            // After close() (and only then: a failure has already failed
            // every caller), send what was queued before hanging up, such as
            // a quitting app's last mouse release.
            let graceful = *writer_stopped.borrow() == Stop::Graceful && sent_ok;
            let _ = tokio::time::timeout_at(until, async {
                if graceful {
                    if let Some(msg) = carried
                        && sink.send(msg).await.is_err()
                    {
                        return;
                    }
                    while let Ok(msg) = out_rx.try_recv() {
                        if sink.send(msg).await.is_err() {
                            break;
                        }
                    }
                }
                let _ = sink.close().await;
            })
            .await;
            writer_written.store(true, Ordering::SeqCst);
        });

        // Reader: route responses to their callers and events to the channel.
        let reader_pending = pending.clone();
        let reader_stop = stop_tx.clone();
        let mut reader_stopped = stop_rx;
        tokio::spawn(async move {
            loop {
                let next = tokio::select! {
                    next = tokio::time::timeout(IDLE_TIMEOUT, source.next()) => next,
                    _ = reader_stopped.changed() => break,
                };
                let text = match next {
                    Ok(Some(Ok(Message::Text(text)))) => text,
                    // Nothing at all, not even a pong, for IDLE_TIMEOUT.
                    Err(_) => break,
                    Ok(None | Some(Ok(Message::Close(_))) | Some(Err(_))) => break,
                    Ok(Some(Ok(_))) => continue,
                };
                let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
                match v["type"].as_str() {
                    Some("response") => {
                        let id = v["id"].as_str().unwrap_or_default().to_string();
                        let entry = reader_pending.lock().unwrap().calls.remove(&id);
                        if let Some((method, reply)) = entry {
                            let seq = v["seq"].as_u64().unwrap_or(0);
                            let result = if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
                                Err(Error::Call {
                                    method,
                                    code: err["code"].as_str().unwrap_or("internal").into(),
                                    status: err["status"].as_u64().unwrap_or(500) as u16,
                                    message: err["message"].as_str().unwrap_or_default().into(),
                                })
                            } else {
                                Ok((seq, v.get("payload").cloned().unwrap_or(Value::Null)))
                            };
                            let _ = reply.send(result);
                        }
                    }
                    Some("event") => {
                        let inner = &v["payload"];
                        let event = Event {
                            seq: v["seq"].as_u64().unwrap_or(0),
                            kind: inner["type"].as_str().unwrap_or_default().to_string(),
                            payload: inner.get("payload").cloned().unwrap_or(Value::Null),
                        };
                        if event_tx.send(event).is_err() {
                            break;
                        }
                    }
                    _ => {} // Newer servers may add message types; skip them.
                }
            }
            // Fail everything still waiting so callers don't hang, and stop
            // the writer so later calls fail right away.
            // Failed first: a caller woken below that calls close() must not
            // turn this into a graceful drain.
            stop_with(&reader_stop, Stop::Failed);
            close_pending(&reader_pending);
        });

        let control = Control {
            server_revision: welcome.api_server_revision.max(welcome.api_revision),
            out: out_tx,
            pending,
            next_id: Arc::new(AtomicU64::new(1)),
            timeout: CALL_TIMEOUT,
            stop: stop_tx,
            written,
        };
        Ok((control, welcome, event_rx))
    }

    /// Capabilities of this server, which may be newer than our negotiated API.
    pub fn server_revision(&self) -> u32 {
        self.server_revision
    }

    /// Call a method and wait for its result.
    /// Queue a request now, in call order like `send`, and return a future
    /// for its result, to await once a batch of them is queued.
    pub fn start(&self, method: &str, payload: Value) -> impl std::future::Future<Output = Result<Value>> + Send + 'static {
        let this = self.clone();
        let method = method.to_string();
        let queued = self.enqueue(&method, payload);
        async move {
            let (id, rx) = queued?;
            this.wait(&method, id, rx).await.map(|(_, v)| v)
        }
    }

    pub async fn call(&self, method: &str, payload: Value) -> Result<Value> {
        self.call_with_seq(method, payload).await.map(|(_, v)| v)
    }

    /// Call a method and also return the response's `seq`, for merging the
    /// result with events (apply only events with a higher seq). Gives up
    /// after the call timeout, so a server that stops answering can't hold
    /// the caller forever.
    pub async fn call_with_seq(&self, method: &str, payload: Value) -> Result<(u64, Value)> {
        let (id, rx) = self.enqueue(method, payload)?;
        self.wait(method, id, rx).await
    }

    async fn wait(&self, method: &str, id: String, rx: ReplyRx) -> Result<(u64, Value)> {
        match tokio::time::timeout(self.timeout, rx).await {
            Ok(reply) => reply.map_err(|_| Error::Closed)?,
            Err(_) => {
                self.pending.lock().unwrap().calls.remove(&id);
                Err(Error::Timeout(method.to_string()))
            }
        }
    }

    /// The same connection with a different call timeout.
    pub fn with_timeout(mut self, timeout: Duration) -> Control {
        self.timeout = timeout;
        self
    }

    /// Hang up. Every clone stops working, calls still waiting fail, and
    /// the socket closes.
    pub fn close(&self) {
        close_gracefully(&self.pending, &self.stop);
    }

    /// Wait, until `deadline` at most, for answers to every request sent so
    /// far to one of `methods`: they've been handled by then, not just
    /// written. Other calls still waiting don't hold it up.
    pub async fn settled(&self, methods: &[&str], deadline: Duration) {
        let until = tokio::time::Instant::now() + deadline;
        let waiting = || self.pending.lock().unwrap().calls.values().any(|(m, _)| methods.contains(&m.as_str()));
        while waiting() && tokio::time::Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Whether the writer has finished, including its attempt to send the
    /// close frame after `close()`.
    pub fn is_hung_up(&self) -> bool {
        self.written.load(Ordering::SeqCst)
    }

    /// A handle that can hang this connection up later without keeping it
    /// open: once every `Control` is dropped the connection closes as usual.
    pub fn hangup(&self) -> Hangup {
        Hangup { pending: self.pending.clone(), stop: self.stop.clone(), written: self.written.clone() }
    }

    /// Whether the connection has gone away.
    pub fn is_closed(&self) -> bool {
        self.pending.lock().unwrap().closed || self.out.is_closed()
    }

    /// Queue a request on the socket right now, in call order, and return
    /// where its response will arrive. Ordered methods (keys, focus, layout)
    /// rely on this: the server runs them in the order they arrive.
    fn enqueue(&self, method: &str, payload: Value) -> Result<(String, ReplyRx)> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed).to_string();
        let (tx, rx) = oneshot::channel();
        let mut request = json!({"type": "request", "id": id, "method": method});
        if !payload.is_null() {
            request["payload"] = payload;
        }
        // Encoded first: a big paste mustn't hold the lock replies need.
        let message = Message::text(request.to_string());
        // Queued under the lock `close` takes, so a request either goes out
        // before the hang-up or is refused, never sent after close returns.
        let mut pending = self.pending.lock().unwrap();
        if pending.closed {
            return Err(Error::Closed);
        }
        if self.out.send(message).is_err() {
            return Err(Error::Closed);
        }
        pending.calls.insert(id.clone(), (method.to_string(), tx));
        Ok((id, rx))
    }

    /// Send a request without waiting for the answer (keys, focus moves).
    /// It's queued before this returns, so calls keep their order.
    pub fn send(&self, method: &str, payload: Value) {
        let method = method.to_string();
        match self.enqueue(&method, payload) {
            Ok((id, rx)) => {
                let this = self.clone();
                tokio::spawn(async move {
                    if let Err(e) = this.wait(&method, id, rx).await {
                        eprintln!("little-arms: {e}");
                    }
                });
            }
            Err(e) => eprintln!("little-arms: {method}: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::UnixListener;

    /// A server that says welcome, then answers nothing. Dropping the
    /// sender it returns hangs up.
    #[allow(clippy::result_large_err)] // tungstenite's handshake callback type
    async fn mute_server(path: &Path) -> oneshot::Sender<()> {
        let listener = UnixListener::bind(path).unwrap();
        let (hang_up, hung_up) = oneshot::channel::<()>();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
            let echo = |_: &Request, mut resp: Response| {
                resp.headers_mut().insert("Sec-WebSocket-Protocol", "rex.control.v1".parse().unwrap());
                Ok(resp)
            };
            let mut ws = tokio_tungstenite::accept_hdr_async(stream, echo).await.unwrap();
            let _hello = ws.next().await;
            let welcome = json!({"type": "welcome", "protocol": "rex.control.v1", "api_revision": API_REVISION});
            ws.send(Message::text(welcome.to_string())).await.unwrap();
            let mut hung_up = hung_up;
            loop {
                tokio::select! {
                    _ = &mut hung_up => break,
                    msg = ws.next() => if msg.is_none() { break },
                }
            }
        });
        hang_up
    }

    /// A server that says welcome and never reads again, then sends one
    /// event when told to. Its socket fills up, so client sends block.
    #[allow(clippy::result_large_err)] // tungstenite's handshake callback type
    async fn deaf_server(path: &Path) -> oneshot::Sender<()> {
        let listener = UnixListener::bind(path).unwrap();
        let (go, went) = oneshot::channel::<()>();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
            let echo = |_: &Request, mut resp: Response| {
                resp.headers_mut().insert("Sec-WebSocket-Protocol", "rex.control.v1".parse().unwrap());
                Ok(resp)
            };
            let mut ws = tokio_tungstenite::accept_hdr_async(stream, echo).await.unwrap();
            let _hello = ws.next().await;
            let welcome = json!({"type": "welcome", "protocol": "rex.control.v1", "api_revision": API_REVISION});
            ws.send(Message::text(welcome.to_string())).await.unwrap();
            let _ = went.await;
            let event = json!({"type": "event", "seq": 1, "payload": {"type": "hosts_changed", "payload": {}}});
            ws.send(Message::text(event.to_string())).await.unwrap();
            // Hold the socket open without reading.
            std::future::pending::<()>().await;
        });
        go
    }

    fn info() -> ClientInfo {
        ClientInfo { kind: "app".into(), platform: "linux".into(), name: "test".into(), version: "0".into(), label: None }
    }

    #[tokio::test]
    async fn calls_time_out_and_fail_when_the_connection_dies() {
        let dir = std::env::temp_dir().join(format!("rex-client-control-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("server.sock");
        let hang_up = mute_server(&path).await;
        let (control, _welcome, _events) = Control::connect_unix(&path, info()).await.unwrap();
        let control = control.with_timeout(Duration::from_millis(200));

        // No answer: the call gives up and forgets its request.
        let err = control.call("session.list", json!({})).await.unwrap_err();
        assert!(matches!(err, Error::Timeout(_)), "{err}");
        assert!(control.pending.lock().unwrap().calls.is_empty());

        // A call waiting when the server hangs up fails right away.
        let slow = control.clone().with_timeout(Duration::from_secs(30));
        let waiting = tokio::spawn(async move { slow.call("session.list", json!({})).await });
        tokio::time::sleep(Duration::from_millis(50)).await;
        drop(hang_up);
        let err = tokio::time::timeout(Duration::from_secs(5), waiting).await.unwrap().unwrap().unwrap_err();
        assert!(matches!(err, Error::Closed), "{err}");
        assert!(control.is_closed());
        assert!(matches!(control.call("server.status", json!({})).await, Err(Error::Closed)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn close_hangs_up() {
        let dir = std::env::temp_dir().join(format!("rex-client-close-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("server.sock");
        let _hang_up = mute_server(&path).await;
        let (control, _welcome, mut events) = Control::connect_unix(&path, info()).await.unwrap();
        let waiting = {
            let control = control.clone();
            tokio::spawn(async move { control.call("session.list", json!({})).await })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;

        control.close();
        let err = tokio::time::timeout(Duration::from_secs(5), waiting).await.unwrap().unwrap().unwrap_err();
        assert!(matches!(err, Error::Closed), "{err}");
        // The reader is gone too, so the event channel ends.
        assert!(tokio::time::timeout(Duration::from_secs(5), events.recv()).await.unwrap().is_none());
        assert!(control.is_closed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // A single thread, so nothing is written until the test yields: the
    // sends are all still queued when close() comes.
    #[tokio::test(flavor = "current_thread")]
    #[allow(clippy::result_large_err)] // tungstenite's handshake callback type
    async fn close_sends_what_was_queued_first() {
        let dir = std::env::temp_dir().join(format!("rex-client-flush-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("server.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let (got_tx, got) = oneshot::channel::<Vec<String>>();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
            let echo = |_: &Request, mut resp: Response| {
                resp.headers_mut().insert("Sec-WebSocket-Protocol", "rex.control.v1".parse().unwrap());
                Ok(resp)
            };
            let mut ws = tokio_tungstenite::accept_hdr_async(stream, echo).await.unwrap();
            let _hello = ws.next().await;
            let welcome = json!({"type": "welcome", "protocol": "rex.control.v1", "api_revision": API_REVISION});
            ws.send(Message::text(welcome.to_string())).await.unwrap();
            let mut methods = Vec::new();
            while let Some(Ok(msg)) = ws.next().await {
                match msg {
                    Message::Text(t) => {
                        let v: Value = serde_json::from_str(&t).unwrap();
                        methods.push(v["method"].as_str().unwrap_or_default().to_string());
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
            let _ = got_tx.send(methods);
        });
        let (control, _welcome, _events) = Control::connect_unix(&path, info()).await.unwrap();
        for i in 0..3 {
            control.send(&format!("test.m{i}"), json!({}));
        }
        control.close();
        let methods = tokio::time::timeout(Duration::from_secs(5), got).await.unwrap().unwrap();
        assert_eq!(methods, ["test.m0", "test.m1", "test.m2"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // A single thread, so the writer can't run until the test yields: a
    // dropped connection must not look hung up before its writer finishes.
    #[tokio::test(flavor = "current_thread")]
    async fn a_hangup_waits_for_the_writer() {
        let dir = std::env::temp_dir().join(format!("rex-client-hangup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("server.sock");
        let _hang_up = mute_server(&path).await;
        let (control, _welcome, _events) = Control::connect_unix(&path, info()).await.unwrap();
        let hangup = control.hangup();
        drop(control);
        assert!(!hangup.is_hung_up());
        tokio::time::timeout(Duration::from_secs(5), async {
            while !hangup.is_hung_up() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_writer_stops_with_the_reader_even_mid_send() {
        let dir = std::env::temp_dir().join(format!("rex-client-writer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("server.sock");
        let go = deaf_server(&path).await;
        let (control, _welcome, events) = Control::connect_unix(&path, info()).await.unwrap();

        // Far more than the socket buffers hold, so the writer blocks in send.
        let big = "x".repeat(1 << 20);
        for _ in 0..16 {
            control.send("noop", json!({"pad": big}));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!control.out.is_closed());

        // With nobody taking events, the next one stops the reader.
        drop(events);
        go.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while !control.out.is_closed() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("writer still blocked");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A server that says welcome, then neither reads nor writes until told
    /// to send one event (`go`), then reads everything when told to
    /// (`read`), reporting the methods it got.
    #[allow(clippy::result_large_err)] // tungstenite's handshake callback type
    async fn stalled_server(path: &Path) -> (oneshot::Sender<()>, oneshot::Sender<()>, oneshot::Receiver<Vec<String>>) {
        let listener = UnixListener::bind(path).unwrap();
        let (go, went) = oneshot::channel::<()>();
        let (read, reading) = oneshot::channel::<()>();
        let (got_tx, got) = oneshot::channel::<Vec<String>>();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
            let echo = |_: &Request, mut resp: Response| {
                resp.headers_mut().insert("Sec-WebSocket-Protocol", "rex.control.v1".parse().unwrap());
                Ok(resp)
            };
            let mut ws = tokio_tungstenite::accept_hdr_async(stream, echo).await.unwrap();
            let _hello = ws.next().await;
            let welcome = json!({"type": "welcome", "protocol": "rex.control.v1", "api_revision": API_REVISION});
            ws.send(Message::text(welcome.to_string())).await.unwrap();
            let _ = went.await;
            let event = json!({"type": "event", "seq": 1, "event": "x", "payload": {}});
            let _ = ws.send(Message::text(event.to_string())).await;
            let _ = reading.await;
            let mut methods = Vec::new();
            while let Some(Ok(msg)) = ws.next().await {
                match msg {
                    Message::Text(t) => {
                        let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
                        if let Some(m) = v["method"].as_str() {
                            methods.push(m.to_string());
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
            let _ = got_tx.send(methods);
        });
        (go, read, got)
    }

    #[tokio::test]
    async fn a_failed_connection_sends_nothing_more() {
        let dir = std::env::temp_dir().join(format!("rex-client-failed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("server.sock");
        let (go, read, got) = stalled_server(&path).await;
        let (control, _welcome, events) = Control::connect_unix(&path, info()).await.unwrap();
        // Block the writer mid-send, then queue more behind it.
        let big = "x".repeat(1 << 20);
        for _ in 0..16 {
            control.send("noop", json!({"pad": big}));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        for i in 0..3 {
            control.send(&format!("test.after{i}"), json!({}));
        }
        // The reader fails (nobody takes its event), failing every caller.
        drop(events);
        go.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while !control.is_closed() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        read.send(()).unwrap();
        let methods = tokio::time::timeout(Duration::from_secs(10), got).await.unwrap().unwrap();
        assert!(methods.iter().all(|m| !m.starts_with("test.after")), "{methods:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn closing_a_stalled_connection_takes_one_deadline() {
        let dir = std::env::temp_dir().join(format!("rex-client-deadline-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("server.sock");
        let _go = deaf_server(&path).await;
        let (control, _welcome, _events) = Control::connect_unix(&path, info()).await.unwrap();
        let big = "x".repeat(1 << 20);
        for _ in 0..16 {
            control.send("noop", json!({"pad": big}));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        let started = std::time::Instant::now();
        control.close();
        tokio::time::timeout(Duration::from_secs(5), async {
            while !control.is_hung_up() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let took = started.elapsed();
        assert!(took < CLOSE_TIMEOUT + Duration::from_millis(400), "{took:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_request_after_close_never_goes_out() {
        let dir = std::env::temp_dir().join(format!("rex-client-afterclose-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("server.sock");
        let (go, read, got) = stalled_server(&path).await;
        drop(go); // this server needn't send its event
        let (control, _welcome, _events) = Control::connect_unix(&path, info()).await.unwrap();
        let big = "x".repeat(1 << 20);
        for _ in 0..16 {
            control.send("noop", json!({"pad": big}));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        control.send("test.before", json!({}));
        control.close();
        let late = control.call("test.late", json!({})).await;
        assert!(matches!(late, Err(Error::Closed)), "{late:?}");
        read.send(()).unwrap();
        let methods = tokio::time::timeout(Duration::from_secs(10), got).await.unwrap().unwrap();
        assert!(!methods.iter().any(|m| m == "test.late"), "{methods:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn settled_waits_for_answers() {
        let dir = std::env::temp_dir().join(format!("rex-client-settled-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("server.sock");
        let _hang_up = mute_server(&path).await;
        let (control, _welcome, _events) = Control::connect_unix(&path, info()).await.unwrap();
        control.send("test.unanswered", json!({}));
        // Nobody answers: settled gives up at its deadline, not before.
        let started = std::time::Instant::now();
        control.settled(&["test.unanswered"], Duration::from_millis(150)).await;
        assert!(started.elapsed() >= Duration::from_millis(140));
        // A call it isn't waiting for doesn't hold it up.
        let started = std::time::Instant::now();
        control.settled(&["block.event"], Duration::from_millis(150)).await;
        assert!(started.elapsed() < Duration::from_millis(50));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
