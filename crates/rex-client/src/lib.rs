//! Client for a Rex server: the `rex.control.v1` control connection and
//! `rex.data.terminal.v1` data streams and terminal uploads. See
//! `docs/research/api-protocol.md`.

mod control;
mod data;
mod endpoint;
mod transport;
mod upload;

pub use control::{ClientInfo, Control, Event, Hangup, Welcome, API_REVISION, CALL_TIMEOUT};
pub use data::{open_terminal_stream, TerminalStream};
pub use endpoint::{ensure_local_server, local_endpoints, local_rex_program, local_socket_path, wait_for_local_server};
pub use transport::{probe_ssh_agent, set_ssh_agent, Endpoint, SshAuth};
pub use upload::{upload_archive, upload_terminal, UploadError};

/// Errors from talking to a Rex server.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("websocket: {0}")]
    WebSocket(#[from] tokio_tungstenite::tungstenite::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("protocol: {0}")]
    Protocol(String),
    #[error("SSH {0}. Retry to connect again.")]
    SshApproval(&'static str),
    #[error("Rex server (rex) is not installed")]
    LocalServerMissing,
    #[error("{method} failed: {code} ({status}): {message}")]
    Call {
        method: String,
        code: String,
        status: u16,
        message: String,
    },
    #[error("connection closed")]
    Closed,
    #[error("{0} timed out")]
    Timeout(String),
}

pub type Result<T> = std::result::Result<T, Error>;
