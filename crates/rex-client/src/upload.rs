//! Terminal and filesystem uploads over `rex.data.bytes.v1`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

use crate::{Control, Endpoint, Error};

const HELLO: u8 = 0x01;
const WELCOME: u8 = 0x81;
const REJECT: u8 = 0x82;

/// How long a closing stream waits for its close frame to go out.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);
const UPLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const UPLOAD_WRITE_TIMEOUT: Duration = Duration::from_secs(15);
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(120);
const UPLOAD_CHUNK: usize = 64 * 1024;

/// A terminal upload failure. An uncertain result must not be retried
/// automatically: Rex may already have pasted the path.
#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    #[error("{0}")]
    Known(&'static str),
    #[error("{0} The upload may have completed; check the terminal before trying again.")]
    Uncertain(&'static str),
}

use UploadError::Known;

fn interrupted(committing: bool, message: &'static str) -> UploadError {
    if committing { UploadError::Uncertain(message) } else { Known(message) }
}

async fn reply_close<S, T>(sink: &mut S, result: T) -> T
where
    S: futures_util::Sink<Message> + Unpin,
{
    // Tungstenite queues the reply while reading; an ack failure cannot change the result.
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, sink.flush()).await;
    result
}

fn upload_ref() -> std::result::Result<String, UploadError> {
    let mut bytes = [0u8; 16];
    rustls::crypto::ring::default_provider().secure_random.fill(&mut bytes)
        .map_err(|_| Known("Could not generate a secure upload reference."))?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let n = u128::from_be_bytes(bytes);
    Ok(format!("upload:{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        n >> 96, (n >> 80) & 0xffff, (n >> 64) & 0xffff, (n >> 48) & 0xffff, n & 0xffffffffffff))
}

/// Upload one file and let Rex paste its path into the specified terminal.
///
/// `control` and `endpoint` must belong to the same connected host and account;
/// callers must retain that association across reconnects. The separate data
/// connection relies on the endpoint's transport trust; it is not cryptographically
/// bound to the control connection. `name` must be a filename, not a path. No
/// retry is attempted. Dropping this future after input may have been sent loses
/// the result, which can be uncertain.
pub async fn upload_terminal(
    control: &Control,
    endpoint: &Endpoint,
    session: &str,
    block: &str,
    name: &str,
    bytes: &[u8],
) -> std::result::Result<(), UploadError> {
    upload_terminal_with_timeouts(control, endpoint, session, block, name, bytes, UPLOAD_TIMEOUT, UPLOAD_WRITE_TIMEOUT).await
}

#[allow(clippy::too_many_arguments)] // Tests exercise transfer and write deadlines independently.
async fn upload_terminal_with_timeouts(
    control: &Control,
    endpoint: &Endpoint,
    session: &str,
    block: &str,
    name: &str,
    bytes: &[u8],
    transfer_timeout: Duration,
    write_timeout: Duration,
) -> std::result::Result<(), UploadError> {
    if session.is_empty() || block.is_empty() {
        return Err(Known("No terminal was selected for the upload."));
    }
    if name.is_empty() || name.len() > 255 || matches!(name, "." | "..")
        || name.chars().any(|c| c.is_control() || c == '/' || c == '\\')
    {
        return Err(Known("The upload name must be a valid filename, not a path."));
    }
    let size = u64::try_from(bytes.len()).map_err(|_| Known("The upload is too large."))?;
    let reference = upload_ref()?;
    // If the pane disappears, only the reply waiter lives on until its normal control timeout.
    let reservation = control.start("com.superlogical.terminal.upload_begin", serde_json::json!({
        "session_id": session, "block_id": block,
        "args": {"ref": reference, "name": name, "size": size}
    }));
    let response = tokio::spawn(reservation).await.map_err(|_| Known("Could not reserve a terminal upload with Rex."))?;
    let response = response.map_err(|err| match err {
        Error::Call { ref code, .. } if code == "too_large" => Known("Rex rejected the upload because it is too large."),
        Error::Call { ref code, .. } if matches!(code.as_str(), "not_found" | "session_not_found" | "method_not_found") => {
            Known("Rex could not find the terminal or upload method.")
        }
        Error::Call { ref code, .. } if matches!(code.as_str(), "not_supported" | "revision_too_low") => {
            Known("This Rex server does not support terminal uploads.")
        }
        Error::Call { .. } => Known("Rex rejected the terminal upload request."),
        _ => Known("Could not reserve a terminal upload with Rex."),
    })?;
    transfer(control, endpoint, response, Body::Image(bytes), Some(transfer_timeout), write_timeout).await
}

/// A detached filesystem block must be closed on success, error and cancellation.
struct FsBlock(Control, String, String);

impl Drop for FsBlock {
    fn drop(&mut self) {
        self.0.send("block.close", serde_json::json!({"session_id": self.1, "block_id": self.2}));
    }
}

/// Stream one tar root into an existing directory. This does not type anything.
/// The caller chooses a fresh root name, since Rex replaces existing files.
/// End with one empty chunk only on success. Dropping the sender aborts.
pub async fn upload_archive(
    control: &Control,
    endpoint: &Endpoint,
    session: &str,
    directory: &str,
    entries: usize,
    size: u64,
    chunks: tokio::sync::mpsc::Receiver<Vec<u8>>,
) -> Result<(), UploadError> {
    // Let the create call finish even if the user cancels during its reply.
    // Its output will drop (and close the block) if nobody awaits it.
    let create = control.clone();
    let sid = session.to_owned();
    let fs = tokio::spawn(async move {
        let block = create.call("session.new_block", serde_json::json!({
            "session_id": sid, "flavor": "com.superlogical.fs.fs"
        })).await.map_err(|_| Known("The server could not start a file transfer."))?;
        let id = block["block_id"].as_str().filter(|id| !id.is_empty())
            .ok_or(Known("Missing Rex transfer block."))?;
        Ok::<_, UploadError>(FsBlock(create, sid, id.to_owned()))
    }).await.map_err(|_| Known("Could not start the file transfer."))??;
    let response = control.call("com.superlogical.fs.upload_begin", serde_json::json!({
        "session_id": session, "block_id": fs.2,
        "args": { "ref": upload_ref()?, "path": format!("{}/", directory.trim_end_matches('/')),
                  "roots": 1, "entries": entries, "size": size }
    })).await.map_err(|_| Known("Rex could not write to the shell folder. Check permissions and free space."))?;
    if response["path"] != directory {
        return Err(Known("The upload directory changed."));
    }
    // Unlike a bounded clipboard image, a folder may take hours to transfer.
    transfer(control, endpoint, response, Body::Archive(chunks), None, UPLOAD_WRITE_TIMEOUT).await
}

enum Body<'a> {
    Image(&'a [u8]),
    Archive(tokio::sync::mpsc::Receiver<Vec<u8>>),
}

impl Body<'_> {
    async fn next(&mut self) -> Result<Vec<u8>, UploadError> {
        match self {
            Self::Image(bytes) => {
                let (chunk, rest) = bytes.split_at(UPLOAD_CHUNK.min(bytes.len()));
                *bytes = rest;
                Ok(chunk.to_vec())
            }
            Self::Archive(chunks) => tokio::time::timeout(UPLOAD_TIMEOUT, chunks.recv()).await
                .map_err(|_| Known("Reading the dropped file timed out."))?
                .ok_or(Known("Could not read all of the dropped files.")),
        }
    }
}

async fn transfer(
    control: &Control,
    endpoint: &Endpoint,
    response: serde_json::Value,
    mut body: Body<'_>,
    transfer_timeout: Option<Duration>,
    write_timeout: Duration,
) -> Result<(), UploadError> {
    // The server issues the ticket during the call; only it knows the exact expiry.
    let received = tokio::time::Instant::now();

    let ticket = response.get("ticket").and_then(|v| v.as_str())
        .ok_or(Known("Rex returned an invalid upload ticket."))?;
    // Both padded and unpadded base64url are used for Rex tickets.
    let raw = match ticket.len() {
        22 => ticket,
        24 if ticket.ends_with("==") => &ticket[..22],
        _ => return Err(Known("Rex returned an invalid upload ticket.")),
    };
    let ticket = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(raw)
        .map_err(|_| Known("Rex returned an invalid upload ticket."))?;
    if ticket.len() != 16 {
        return Err(Known("Rex returned an invalid upload ticket."));
    }
    let ttl = response.get("expires_in_ms").and_then(|v| v.as_u64()).filter(|&ms| ms > 0)
        .ok_or(Known("Rex returned an invalid upload ticket expiry."))?;
    let expires = received.checked_add(Duration::from_millis(ttl))
        .ok_or(Known("Rex returned an invalid upload ticket expiry."))?;
    if tokio::time::Instant::now() >= expires {
        return Err(Known("The Rex upload ticket expired."));
    }
    let deadline = expires.min(tokio::time::Instant::now() + UPLOAD_CONNECT_TIMEOUT);
    let timeout_error = || Known("The Rex upload ticket expired or the connection timed out.");
    let mut ws = tokio::time::timeout_at(deadline, endpoint.websocket("/api/data", "rex.data.bytes.v1"))
        .await.map_err(|_| timeout_error())?
        .map_err(|_| Known("Could not open the Rex upload connection."))?;
    let ready = tokio::time::timeout_at(deadline, async {
        let mut hello = vec![HELLO];
        hello.extend_from_slice(&ticket);
        ws.send(Message::binary(hello)).await.map_err(|_| Known("Could not send the Rex upload ticket."))?;
        loop {
            match ws.next().await {
                Some(Ok(Message::Binary(frame))) if frame.len() == 32 && frame[0] == WELCOME
                    && frame[17..20] == [0, 0, 0] && frame[24..32].iter().any(|&b| b != 0) => return Ok(true),
                Some(Ok(Message::Binary(frame))) if frame.len() == 2 && frame[0] == REJECT => {
                    return Err(Known(match frame[1] {
                        0x01 => "The Rex upload ticket is invalid or expired. Try pasting again.",
                        0x02 => "Rex already has a connection to this upload stream. Try pasting again.",
                        0x03 => "The Rex upload stream is unavailable. Check that the terminal is still open.",
                        0x04 => "Rex has reached a connection limit. Try again later.",
                        0x05 => "Rex rejected the upload handshake as invalid or timed out. Try pasting again.",
                        0x06 => "Rex encountered a server error opening the upload stream. Try again later.",
                        0x07 => "The Rex upload ticket is for a different protocol. Check server compatibility.",
                        _ => "Rex rejected the upload handshake for an unknown reason. Check server compatibility.",
                    }));
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Close(_))) => return Ok(false),
                Some(Err(_)) | None => return Err(Known("The Rex upload connection closed before it was ready.")),
                _ => return Err(Known("Rex sent a malformed upload handshake. Check server compatibility.")),
            }
        }
    }).await.map_err(|_| timeout_error())??;
    if !ready {
        return reply_close(&mut ws, Err(Known("The Rex upload connection closed before it was ready."))).await;
    }

    let deadline = transfer_timeout.map(|limit| tokio::time::Instant::now() + limit);
    let (mut sink, mut source) = ws.split();
    let mut output_closed = false;
    let committing = AtomicBool::new(false);
    // An empty binary message is the input half-close, not another data chunk.
    loop {
        let chunk = body.next().await?;
        let last = chunk.is_empty();
        if control.is_closed() {
            return Err(Known("The Rex control connection closed before the upload finished."));
        }
        let write_deadline = tokio::time::Instant::now() + write_timeout;
        let write_deadline = deadline.map_or(write_deadline, |limit| limit.min(write_deadline));
        let outcome = {
            let send = async {
                // A server close may be read before this send is first polled.
                if last { committing.store(true, Ordering::Relaxed); }
                sink.send(Message::binary(chunk)).await
            };
            let timeout = tokio::time::sleep_until(write_deadline);
            tokio::pin!(send, timeout);
            loop {
                tokio::select! {
                    biased;
                    _ = &mut timeout => return Err(interrupted(committing.load(Ordering::Relaxed), "Sending the Rex upload timed out.")),
                    message = source.next() => {
                        let close = matches!(&message, Some(Ok(Message::Close(_))));
                        if let Some(result) = upload_message(message, committing.load(Ordering::Relaxed), false, &mut output_closed) {
                            break Some((close, result));
                        }
                    }
                    sent = &mut send => {
                        match sent {
                            Ok(()) => break None,
                            Err(_) => return Err(interrupted(committing.load(Ordering::Relaxed), "The Rex upload connection was lost.")),
                        }
                    }
                }
            }
        };
        if let Some((close, result)) = outcome {
            return if close { reply_close(&mut sink, result).await } else { result };
        }
        if last { break; }
    }
    let deadline = deadline.unwrap_or_else(|| tokio::time::Instant::now() + UPLOAD_TIMEOUT);
    loop {
        if tokio::time::Instant::now() >= deadline {
            return Err(interrupted(true, "Waiting for the Rex upload result timed out."));
        }
        let message = tokio::time::timeout_at(deadline, source.next()).await
            .map_err(|_| interrupted(true, "Waiting for the Rex upload result timed out."))?;
        let close = matches!(&message, Some(Ok(Message::Close(_))));
        if let Some(result) = upload_message(message, true, true, &mut output_closed) {
            return if close { reply_close(&mut sink, result).await } else { result };
        }
    }
}

/// Interpret the server's output half-close and final WebSocket status. Never
/// include the peer's free-form reason in an error shown to the user.
fn upload_message(
    message: Option<std::result::Result<Message, tokio_tungstenite::tungstenite::Error>>,
    committing: bool,
    input_closed: bool,
    output_closed: &mut bool,
) -> Option<std::result::Result<(), UploadError>> {
    match message {
        Some(Ok(Message::Binary(bytes))) if bytes.is_empty() && !*output_closed => {
            *output_closed = true;
            None
        }
        Some(Ok(Message::Ping(_) | Message::Pong(_))) => None,
        Some(Ok(Message::Close(Some(frame)))) if u16::from(frame.code) == 1000
            && frame.reason.is_empty() && input_closed => Some(Ok(())),
        // Rex's block-closed and data-rule-violation statuses indicate failure.
        Some(Ok(Message::Close(Some(frame)))) if matches!(u16::from(frame.code), 4000 | 4006) => {
            Some(Err(Known("Rex rejected or aborted the terminal upload.")))
        }
        Some(Ok(Message::Close(Some(frame)))) if u16::from(frame.code) == 1000 => {
            Some(Err(interrupted(committing, "Rex sent an unexpected upload completion.")))
        }
        Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
            Some(Err(interrupted(committing, "The Rex upload connection closed without a confirmed result.")))
        }
        _ => Some(Err(interrupted(committing, "Rex sent a malformed upload frame."))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::{UnixListener, UnixStream};
    use tokio_tungstenite::tungstenite::protocol::CloseFrame;

    type Peer = tokio_tungstenite::WebSocketStream<UnixStream>;
    const PEER_SECRET: &str = "DO-NOT-EXPOSE-SECRET";

    #[derive(Clone, Copy, Debug)]
    enum UploadCase {
        Success,
        SuccessNoOutput,
        SlowReservation,
        Unsupported,
        BadName,
        BadTicket,
        BadExpiry,
        Expired,
        Rejected(u8),
        TruncatedReject,
        ExtendedReject,
        HandshakeClose,
        BadWelcome,
        BadReserved,
        BadNonce,
        EarlyDisconnect,
        CloseBeforeInput,
        EarlyClose,
        Failure,
        UnexpectedClose,
        LostResult,
        StalledResult,
        StalledWrite,
        BadResult,
    }

    #[allow(clippy::result_large_err)] // tungstenite's handshake callback type
    async fn upgrade_peer(stream: UnixStream, path: &str, protocol: &'static str) -> Peer {
        use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
        tokio_tungstenite::accept_hdr_async(stream, |req: &Request, mut resp: Response| {
            assert_eq!(req.uri().path(), path);
            assert_eq!(req.headers()["sec-websocket-protocol"], protocol);
            resp.headers_mut().insert("Sec-WebSocket-Protocol", protocol.parse().unwrap());
            Ok(resp)
        }).await.unwrap()
    }

    fn close_frame(code: u16, reason: &'static str) -> Message {
        Message::Close(Some(CloseFrame { code: code.into(), reason: reason.into() }))
    }

    async fn close_and_expect_reply(ws: &mut Peer, close: Message) {
        ws.send(close.clone()).await.unwrap();
        let reply = tokio::time::timeout(Duration::from_secs(2), ws.next()).await.expect("close reply timed out");
        assert_eq!(reply.unwrap().unwrap(), close);
    }

    async fn reject_handshake(ws: &mut Peer, frame: Vec<u8>) {
        ws.send(Message::binary(frame)).await.unwrap();
        let next = tokio::time::timeout(Duration::from_millis(300), ws.next()).await;
        assert!(!matches!(next, Ok(Some(Ok(Message::Binary(_))))), "upload bytes after rejected handshake");
    }

    async fn serve_upload_data(mut ws: Peer, case: UploadCase, expected: &[u8]) {
        use UploadCase::*;
        let Message::Binary(hello) = ws.next().await.unwrap().unwrap() else { panic!("data hello") };
        assert_eq!(&hello[..], &[&[HELLO][..], &[7u8; 16][..]].concat());
        let mut welcome = vec![0; 32];
        welcome[0] = WELCOME;
        welcome[24] = 1;
        match case {
            Rejected(reason) => reject_handshake(&mut ws, vec![REJECT, reason]).await,
            TruncatedReject => reject_handshake(&mut ws, vec![REJECT]).await,
            ExtendedReject => reject_handshake(&mut ws, [&[REJECT, 1][..], PEER_SECRET.as_bytes()].concat()).await,
            Expired => {
                tokio::time::sleep(Duration::from_millis(300)).await;
                assert!(!matches!(ws.next().await, Some(Ok(Message::Binary(_)))), "upload bytes after handshake timeout");
            }
            HandshakeClose => close_and_expect_reply(&mut ws, Message::Close(None)).await,
            CloseBeforeInput => {
                ws.feed(Message::binary(welcome)).await.unwrap();
                close_and_expect_reply(&mut ws, close_frame(1000, "")).await;
            }
            BadWelcome => ws.send(Message::binary(vec![WELCOME])).await.unwrap(),
            BadReserved | BadNonce => {
                if matches!(case, BadReserved) { welcome[17] = 1; } else { welcome[24] = 0; }
                ws.send(Message::binary(welcome)).await.unwrap();
            }
            _ => {
                ws.send(Message::binary(welcome)).await.unwrap();
                receive_upload(&mut ws, case, expected).await;
            }
        }
    }

    async fn receive_upload(ws: &mut Peer, case: UploadCase, expected: &[u8]) {
        use UploadCase::*;
        if !matches!(case, SuccessNoOutput) {
            ws.send(Message::binary(Vec::new())).await.unwrap();
        }
        match case {
            StalledWrite => {
                tokio::time::sleep(Duration::from_millis(600)).await;
                return;
            }
            EarlyDisconnect => {
                let _ = ws.next().await;
                return;
            }
            EarlyClose => {
                let Message::Binary(chunk) = ws.next().await.unwrap().unwrap() else { panic!("upload bytes") };
                assert!(!chunk.is_empty());
                let close = close_frame(1000, "");
                ws.send(close.clone()).await.unwrap();
                loop {
                    match tokio::time::timeout(Duration::from_secs(2), ws.next()).await.unwrap().unwrap().unwrap() {
                        Message::Binary(chunk) => assert!(!chunk.is_empty(), "unexpected input half-close"),
                        reply => { assert_eq!(reply, close); return; }
                    }
                }
            }
            _ => {}
        }
        let mut received = Vec::new();
        loop {
            let Message::Binary(chunk) = ws.next().await.unwrap().unwrap() else { panic!("upload bytes") };
            if chunk.is_empty() { break; }
            assert!(chunk.len() <= UPLOAD_CHUNK);
            received.extend_from_slice(&chunk);
        }
        assert_eq!(received, expected);
        match case {
            Success | SuccessNoOutput | SlowReservation => close_and_expect_reply(ws, close_frame(1000, "")).await,
            Failure => close_and_expect_reply(ws, close_frame(4006, PEER_SECRET)).await,
            UnexpectedClose => close_and_expect_reply(ws, close_frame(1011, "")).await,
            BadResult => ws.send(Message::binary(b"unexpected".to_vec())).await.unwrap(),
            StalledResult => tokio::time::sleep(Duration::from_millis(400)).await,
            LostResult => {}
            _ => unreachable!(),
        }
    }

    async fn fake_upload(case: UploadCase, data: Vec<u8>) -> Result<(), UploadError> {
        use std::sync::atomic::AtomicU64;
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("rex-upload-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("server.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let expected = data.clone();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut control = upgrade_peer(stream, "/api/control", "rex.control.v1").await;
            let Message::Text(hello) = control.next().await.unwrap().unwrap() else { panic!("control hello") };
            let hello: serde_json::Value = serde_json::from_str(&hello).unwrap();
            assert_eq!(hello["api_revision"], crate::API_REVISION);
            control.send(Message::text(serde_json::json!({
                "type": "welcome", "protocol": "rex.control.v1", "api_revision": crate::API_REVISION
            }).to_string())).await.unwrap();
            if matches!(case, UploadCase::BadName) {
                assert!(tokio::time::timeout(Duration::from_millis(100), control.next()).await.is_err());
                assert!(tokio::time::timeout(Duration::from_millis(100), listener.accept()).await.is_err());
                return;
            }
            let Message::Text(request) = control.next().await.unwrap().unwrap() else { panic!("upload request") };
            let request: serde_json::Value = serde_json::from_str(&request).unwrap();
            assert_eq!(request["method"], "com.superlogical.terminal.upload_begin");
            assert_eq!(request["payload"]["session_id"], "session:target");
            assert_eq!(request["payload"]["block_id"], "block:target");
            assert_eq!(request["payload"]["args"]["name"], "image name.png");
            assert_eq!(request["payload"]["args"]["size"], expected.len() as u64);
            let reference = request["payload"]["args"]["ref"].as_str().unwrap();
            assert_upload_ref(reference);
            let ticket = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([7u8; 16]);
            let response = if matches!(case, UploadCase::Unsupported) {
                serde_json::json!({"type":"response", "id":request["id"], "seq":1,
                    "error":{"code":"method_not_found", "status":404, "message":PEER_SECRET}})
            } else {
                if matches!(case, UploadCase::SlowReservation) {
                    tokio::time::sleep(Duration::from_millis(800)).await;
                }
                serde_json::json!({"type":"response", "id":request["id"], "seq":1, "payload":{
                    "ticket": if matches!(case, UploadCase::BadTicket) { PEER_SECRET } else { &ticket },
                    "expires_in_ms": if matches!(case, UploadCase::BadExpiry) { 0 }
                        else if matches!(case, UploadCase::Expired) { 150 }
                        else if matches!(case, UploadCase::SlowReservation) { 500 } else { 10_000 }
                }})
            };
            control.send(Message::text(response.to_string())).await.unwrap();

            if matches!(case, UploadCase::Unsupported | UploadCase::BadTicket | UploadCase::BadExpiry) {
                assert!(tokio::time::timeout(Duration::from_millis(100), listener.accept()).await.is_err());
            } else {
                let (stream, _) = tokio::time::timeout(Duration::from_secs(3), listener.accept()).await.unwrap().unwrap();
                let ws = upgrade_peer(stream, "/api/data", "rex.data.bytes.v1").await;
                serve_upload_data(ws, case, &expected).await;
            }
            assert!(tokio::time::timeout(Duration::from_millis(100), listener.accept()).await.is_err());
            // No retry or separate block.event may be sent on the control connection.
            if let Ok(Some(Ok(Message::Text(extra)))) = tokio::time::timeout(Duration::from_millis(100), control.next()).await {
                panic!("unexpected second control request: {extra}");
            }
        });
        let endpoint = Endpoint::Unix(path);
        let info = crate::ClientInfo { kind: "app".into(), platform: "linux".into(), name: "test".into(), version: "0".into(), label: None };
        let (control, welcome, _events) = Control::connect(&endpoint, info).await.unwrap();
        assert_eq!(welcome.api_revision, crate::API_REVISION);
        let name = if matches!(case, UploadCase::BadName) { "../secret.png" } else { "image name.png" };
        let result = tokio::time::timeout(Duration::from_secs(5), async {
            match case {
                UploadCase::StalledResult => upload_terminal_with_timeouts(&control, &endpoint, "session:target", "block:target", name, &data,
                    Duration::from_millis(150), UPLOAD_WRITE_TIMEOUT).await,
                UploadCase::StalledWrite => upload_terminal_with_timeouts(&control, &endpoint, "session:target", "block:target", name, &data,
                    Duration::from_secs(3), Duration::from_millis(150)).await,
                _ => {
                    let upload = upload_terminal(&control, &endpoint, "session:target", "block:target", name, &data);
                    fn assert_send<T: Send>(_: &T) {}
                    assert_send(&upload);
                    upload.await
                }
            }
        }).await.expect("upload did not finish");
        tokio::time::timeout(Duration::from_secs(5), server).await.unwrap().unwrap();
        control.close();
        let _ = std::fs::remove_dir_all(&dir);
        result
    }

    #[tokio::test]
    async fn upload_sends_exact_bytes_and_finishes_once() {
        fake_upload(UploadCase::Success, vec![42; UPLOAD_CHUNK * 2 + 7]).await.unwrap();
        fake_upload(UploadCase::SuccessNoOutput, vec![]).await.unwrap();
        fake_upload(UploadCase::SlowReservation, vec![42; 70]).await.unwrap();
    }

    async fn known_failure(case: UploadCase, data: Vec<u8>) -> String {
        let err = fake_upload(case, data).await.unwrap_err();
        assert!(matches!(err, UploadError::Known(_)), "{case:?}: {err}");
        let message = err.to_string();
        assert!(!message.contains(PEER_SECRET), "{case:?} exposed peer text");
        message
    }

    #[tokio::test]
    async fn upload_fails_known_before_commit_or_on_rex_rejection() {
        use UploadCase::*;
        for case in [Unsupported, BadName, BadTicket, BadExpiry, HandshakeClose, BadWelcome, BadReserved, BadNonce, Failure,
                     Rejected(0x01), Rejected(0xff), TruncatedReject, ExtendedReject] {
            known_failure(case, vec![42; 70]).await;
        }
        assert_eq!(known_failure(Expired, vec![42; 70]).await, "The Rex upload ticket expired or the connection timed out.");
        known_failure(CloseBeforeInput, vec![]).await;
        for case in [EarlyDisconnect, EarlyClose] {
            known_failure(case, vec![42; 16 * 1024 * 1024]).await;
        }
    }

    #[tokio::test]
    async fn stalled_write_uses_its_own_timeout() {
        let message = known_failure(UploadCase::StalledWrite, vec![42; 16 * 1024 * 1024]).await;
        assert_eq!(message, "Sending the Rex upload timed out.");
    }

    #[tokio::test]
    async fn lost_or_malformed_final_result_is_uncertain() {
        for case in [UploadCase::LostResult, UploadCase::StalledResult, UploadCase::BadResult, UploadCase::UnexpectedClose] {
            let err = fake_upload(case, vec![42; 70]).await.unwrap_err();
            assert!(matches!(err, UploadError::Uncertain(_)), "{case:?}: {err}");
        }
    }

    #[test]
    fn close_during_the_final_write_is_uncertain() {
        let close = Some(Ok(close_frame(1000, "")));
        assert!(matches!(upload_message(close, true, false, &mut false), Some(Err(UploadError::Uncertain(_)))));
    }

    fn assert_upload_ref(reference: &str) {
        let uuid = reference.strip_prefix("upload:").unwrap().as_bytes();
        assert_eq!(uuid.len(), 36);
        for (i, &c) in uuid.iter().enumerate() {
            if [8, 13, 18, 23].contains(&i) {
                assert_eq!(c, b'-');
            } else {
                assert!(c.is_ascii_digit() || (b'a'..=b'f').contains(&c));
            }
        }
        assert_eq!(uuid[14], b'4');
        assert!((b'8'..=b'9').contains(&uuid[19]) || (b'a'..=b'b').contains(&uuid[19]));
    }

    #[test]
    fn successive_uploads_use_different_references() {
        let a = upload_ref().unwrap();
        let b = upload_ref().unwrap();
        assert_ne!(a, b);
    }
}
