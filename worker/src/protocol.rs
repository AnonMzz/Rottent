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
        #[cfg(windows)]
        legacy: bool,
    },
    Stop {
        id: String,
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
    Progress(Progress),
    Failed { id: String },
    Fatal { reason: String },
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Peer {
    pub address: std::net::SocketAddr,
    pub received: u64,
    pub download: Option<u64>,
    pub upload: Option<u64>,
}
