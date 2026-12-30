// Shared by the native UI and the isolated engine. JSON lines over the guest’s
// private stdin/stdout stream. No network service listens for commands.
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone)]
pub enum Source {
    Magnet(String),
    Torrent(String),
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Command {
    // Shared BitTorrent payload budget in bytes/s. Zero means unlimited.
    Limits {
        download: u32,
        upload: u32,
        no_upload: bool,
    },
    Start {
        id: String,
        source: Source,
        directory: String,
        // Index in the fixed set of working folders shared at session startup.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        volume: Option<usize>,
        #[cfg(windows)]
        legacy: bool,
    },
    Release {
        id: String,
    },
    Stop {
        id: String,
    },
    Fetch {
        request: u64,
        url: String,
        torrent: bool,
    },
    Cloud {
        request: u64,
        task: serde_json::Value,
    },
    VideoRead {
        request: u64,
        offset: u64,
        #[serde(default)]
        cache_only: bool,
    },
    CancelCloud {
        request: u64,
    },
    Ping,
    Quit,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct Progress {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    pub id: String,
    pub name: Option<String>,
    pub total: u64,
    pub done: u64,
    pub download: u64,
    pub upload: u64,
    pub peers: Vec<Peer>,
    pub checking: bool,
    pub finished: bool,
}

// Only send a stable cause across the session boundary. The original error
// can contain private paths, tracker URLs or credentials.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    DiskFull,
    Write,
    #[default]
    #[serde(other)]
    Other,
}

impl Failure {
    pub fn from_error(error: &anyhow::Error) -> Self {
        use std::io::{Error, ErrorKind};
        for cause in error.chain() {
            let kind = if let Some(io) = cause.downcast_ref::<Error>() {
                #[cfg(windows)]
                if matches!(io.raw_os_error(), Some(39 | 112 | 1295)) {
                    return Self::DiskFull;
                }
                Some(io.kind())
            } else {
                cause
                    .downcast_ref::<serde_json::Error>()
                    .and_then(|e| e.io_error_kind())
            };
            if matches!(
                kind,
                Some(ErrorKind::StorageFull | ErrorKind::QuotaExceeded)
            ) {
                return Self::DiskFull;
            }
        }
        Self::Other
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Ready,
    Released {
        id: String,
    },
    Cloud {
        request: u64,
        #[serde(flatten)]
        reply: CloudReply,
    },
    Fetched {
        request: u64,
        response: WebResponse,
    },
    Progress(Progress),
    Failed {
        id: String,
        #[serde(default)]
        reason: Failure,
    },
    Fatal {
        reason: String,
    },
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Peer {
    pub address: std::net::SocketAddr,
    pub received: u64,
    pub download: Option<u64>,
    pub upload: Option<u64>,
}

// One hop only. Redirects (including magnet: locations) go back to the UI
// for validation and routing. Never send raw HTTP errors containing API keys.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebResponse {
    Data(String),
    Redirect(String),
    Status(u16),
    TooLarge,
    Timeout,
    Unavailable,
}

impl std::fmt::Debug for WebResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WebResponse [redacted]")
    }
}

pub const MAX_FEED: usize = 4 * 1024 * 1024;
pub const MAX_TORRENT: usize = 16 * 1024 * 1024;

// Opaque S3 upload and part receipts. No payload, filename or encryption key.
#[derive(Serialize, Deserialize, Debug, Default)]
pub struct Multipart {
    pub id: String,
    pub salt: String,
    pub check: String,
    #[serde(default)]
    pub etags: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct CloudReply {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    pub cancelled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preloaded: Option<u8>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub preload_limited: bool,
    pub offset: u64,
    pub finished: bool,
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Failure>,
    pub name: Option<String>,
    pub total: u64,
    pub done: u64,
    pub download: u64,
    pub upload: u64,
    pub buffer_full: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eta_seconds: Option<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub peers: Vec<Peer>,
    pub confirmed: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume: Option<Box<Multipart>>,
    pub part: usize,
    pub etag: Option<String>,
    pub completed: usize,
    pub objects: Vec<CloudObject>,
    pub more: bool,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct CloudObject {
    pub name: Option<String>,
    pub key: String,
    pub size: u64,
}
