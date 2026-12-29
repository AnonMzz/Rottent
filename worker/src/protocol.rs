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
    CancelCloud {
        request: u64,
    },
    Ping,
    Quit,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct Progress {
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

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Ready,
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

#[derive(Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct CloudReply {
    pub finished: bool,
    pub error: Option<String>,
    pub name: Option<String>,
    pub total: u64,
    pub done: u64,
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
