// The TV can list, open and seek inside a video. It never supplies a local
// path, a bucket key, a cloud command or a URL to the Mac.
mod server;
use crate::{
    Desk,
    cinema::Clip,
    model::Store,
    player,
    protocol::{CloudReply, Command},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::OpenOptions,
    os::unix::fs::OpenOptionsExt,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;
use zeroize::Zeroizing;

const FILE: &str = "apple-tv.json";
const PAIR_TTL: Duration = Duration::from_secs(120);

#[derive(Clone, Copy)]
pub enum Action {
    Start,
    Stop,
    Approve,
    Reject,
    Forget,
}

#[derive(Serialize, Deserialize)]
struct Identity {
    cert: Vec<u8>,
    key: Zeroizing<Vec<u8>>,
    paired: Option<String>,
}

fn digest(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

struct Pair {
    hash: String,
    nonce: String,
    code: String,
    since: Instant,
}

struct Response(u16, Vec<u8>);
type Reply = Sender<Response>;
fn answer(reply: &Reply, status: u16, data: Value) {
    let _ = reply.send(Response(status, data.to_string().into_bytes()));
}
struct Request {
    token: String,
    path: String,
    reply: Reply,
}
struct Pending {
    id: u64,
    start: Instant,
    reply: Reply,
    commands: Sender<Command>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        let _ = self
            .commands
            .send(Command::CancelCloud { request: self.id });
    }
}
struct Playing {
    id: String,
    access: Instant,
    reads: Sender<(u64, Reply)>,
    remote: Option<(Pending, Sender<CloudReply>)>,
}

impl Playing {
    fn start(mut source: impl player::Source + 'static, size: u64, reply: &Reply) -> Self {
        let id = Uuid::new_v4().simple().to_string();
        let (reads, rx) = mpsc::channel::<(u64, Reply)>();
        thread::spawn(move || {
            for (offset, tx) in rx {
                let mut data = vec![0; size.saturating_sub(offset).min(1 << 20) as usize];
                match source.read(offset, &mut data, false) {
                    Ok(n) if n > 0 => {
                        data.truncate(n);
                        let _ = tx.send(Response(200, data));
                    }
                    _ => {
                        answer(&tx, 502, json!({}));
                        break;
                    }
                }
            }
        });
        answer(reply, 200, json!({"session":id,"size":size}));
        Self {
            id,
            access: Instant::now(),
            reads,
            remote: None,
        }
    }
}

pub struct Share {
    pub server: server::Listener,
    rx: Receiver<Request>,
    identity: Identity,
    pin: String,
    pairing: Option<Pair>,
    rejected: Option<String>,
    cloud: HashMap<String, String>,
    after: Option<(String, String)>,
    listing: Option<Pending>,
    opening: Option<Pending>,
    playing: Option<Playing>,
}

impl Share {
    fn start(store: &Store, local_only: bool) -> Result<Self> {
        let identity = match store.read_private::<Identity>(FILE, 32 * 1024)? {
            Some(data) => data,
            None => {
                let pair = rcgen::generate_simple_self_signed(vec!["rottent.local".into()])?;
                let data = Identity {
                    cert: pair.cert.der().to_vec(),
                    key: Zeroizing::new(pair.signing_key.serialize_der()),
                    paired: None,
                };
                store.write_private(FILE, &data)?;
                data
            }
        };
        let (tx, rx) = mpsc::channel();
        let server = server::Listener::start(&identity, tx, local_only)?;
        Ok(Self {
            server,
            rx,
            pin: digest(&identity.cert),
            identity,
            pairing: None,
            rejected: None,
            cloud: HashMap::new(),
            after: None,
            listing: None,
            opening: None,
            playing: None,
        })
    }

    pub fn paired(&self) -> bool {
        self.identity.paired.is_some()
    }
    pub fn code(&self) -> Option<&str> {
        self.pairing.as_ref().map(|p| p.code.as_str())
    }
    pub fn playing(&self) -> bool {
        self.playing.is_some()
    }
    pub fn reset_cloud(&mut self) {
        self.cloud.clear();
        self.after = None;
        self.listing = None;
        self.opening = None;
        if self.playing.as_ref().is_some_and(|p| p.remote.is_some()) {
            self.playing = None
        }
    }

    fn pair(&mut self, hash: String, reply: &Reply) {
        if self.identity.paired.as_ref() == Some(&hash) {
            answer(reply, 200, json!({"approved":true}));
            return;
        }
        if self.paired() || self.rejected.as_ref() == Some(&hash) {
            answer(reply, 403, json!({}));
            return;
        }
        if self.pairing.is_none() {
            let nonce = Uuid::new_v4().simple().to_string();
            let proof = Sha256::digest(format!("{}:{}:{}", self.pin, hash, nonce));
            let code = format!(
                "{:06}",
                u32::from_be_bytes(proof[..4].try_into().unwrap()) % 1_000_000
            );
            self.pairing = Some(Pair {
                hash: hash.clone(),
                nonce,
                code,
                since: Instant::now(),
            });
        }
        let pair = self.pairing.as_ref().unwrap();
        if pair.hash == hash {
            answer(reply, 202, json!({"nonce":pair.nonce}));
        } else {
            answer(reply, 409, json!({}));
        }
    }

    fn request(&mut self, desk: &mut Desk, req: &Request) -> Result<()> {
        let path = req.path.as_str();
        let reply = &req.reply;
        if path == "/hello" {
            answer(reply, 200, json!({"pin":self.pin,"version":1}));
            return Ok(());
        }
        if req.token.len() != 64 || !req.token.bytes().all(|c| c.is_ascii_hexdigit()) {
            answer(reply, 401, json!({}));
            return Ok(());
        }
        let hash = digest(&req.token);
        if path == "/pair" {
            self.pair(hash, reply);
            return Ok(());
        }
        if self.identity.paired.as_ref() != Some(&hash) {
            answer(reply, 401, json!({}));
            return Ok(());
        }
        if path == "/local" {
            let mut rows = Vec::new();
            for item in &desk.library.items {
                if desk.folder.video_dir(item).is_none() {
                    continue;
                }
                for file in item.videos.iter().flatten() {
                    let Some(name) = file.file_name().and_then(|n| n.to_str()) else {
                        continue;
                    };
                    if let Some(clip) = Clip::from_name(name) {
                        let id = local_id(&item.id, file);
                        rows.push(row(&id, clip, name, "Mac"));
                    }
                }
            }
            answer(
                reply,
                200,
                json!({"videos":rows,"cloud":desk.drive.config.is_some(),"online":desk.online()}),
            );
        } else if let Some(cursor) = path.strip_prefix("/cloud/") {
            if self.listing.is_some() {
                answer(reply, 409, json!({}));
                return Ok(());
            }
            let Some(cfg) = desk.drive.config.as_ref().filter(|_| desk.online()) else {
                answer(reply, 503, json!({}));
                return Ok(());
            };
            let mut task = cfg.task("list");
            if cursor == "first" {
                self.cloud.clear();
                self.after = None;
            } else {
                let (_, key) = self
                    .after
                    .as_ref()
                    .filter(|(k, _)| k == cursor)
                    .context("page")?;
                task["after"] = json!(key);
            }
            self.listing = Some(pending(desk, task, reply)?);
        } else if let Some(id) = path.strip_prefix("/open/") {
            if self.opening.is_some() {
                answer(reply, 409, json!({}));
                return Ok(());
            }
            if let Some(key) = self.cloud.get(id) {
                let mut task = desk.drive.config.as_ref().context("S3")?.task("video");
                task["key"] = json!(key);
                task["multi"] = json!(desk.folder.multiple_volumes());
                self.playing = None;
                self.opening = Some(pending(desk, task, reply)?);
            } else {
                let (item, index) = desk
                    .library
                    .items
                    .iter()
                    .find_map(|i| {
                        i.videos
                            .as_ref()?
                            .iter()
                            .position(|f| local_id(&i.id, f) == id)
                            .map(|pos| (i, pos))
                    })
                    .context("vidéo")?;
                let path = desk.folder.video_path(item, index)?;
                let f = OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                    .open(path)?;
                let meta = f.metadata()?;
                ensure!(meta.is_file() && meta.len() > 0);
                self.playing = Some(Playing::start(f, meta.len(), reply));
            }
        } else if let Some(read) = path.strip_prefix("/read/") {
            let (id, offset) = read.split_once('/').context("position")?;
            let active = self
                .playing
                .as_mut()
                .filter(|a| a.id == id)
                .context("session")?;
            active.access = Instant::now();
            active
                .reads
                .send((offset.parse()?, reply.clone()))
                .ok()
                .context("lecture")?;
        } else if let Some(id) = path.strip_prefix("/close/") {
            if self.playing.as_ref().is_some_and(|a| a.id == id) {
                self.playing = None
            }
            answer(reply, 200, json!({}));
        } else {
            answer(reply, 404, json!({}));
        }
        Ok(())
    }

    pub fn handles(&self, id: u64) -> bool {
        self.listing.as_ref().is_some_and(|p| p.id == id)
            || self.opening.as_ref().is_some_and(|p| p.id == id)
            || self
                .playing
                .as_ref()
                .and_then(|a| a.remote.as_ref())
                .is_some_and(|(p, _)| p.id == id)
    }

    pub fn event(&mut self, id: u64, reply: CloudReply) {
        if self.listing.as_ref().is_some_and(|p| p.id == id) {
            if !reply.finished {
                return;
            }
            let pending = self.listing.take().unwrap();
            if reply.error.is_some() || reply.cancelled {
                answer(&pending.reply, 502, json!({}));
                return;
            }
            self.after = reply
                .objects
                .last()
                .filter(|_| reply.more)
                .map(|o| (Uuid::new_v4().simple().to_string(), o.key.clone()));
            let mut rows = Vec::new();
            let mut locked = 0;
            for obj in reply.objects {
                if obj.key.ends_with(".rottent-aes") && obj.name.is_none() {
                    locked += 1;
                    continue;
                }
                if let Some(clip) = Clip::from_object(&obj) {
                    let id = digest(format!("s3:{}", obj.key));
                    let name = obj
                        .name
                        .as_ref()
                        .unwrap_or(&obj.key)
                        .rsplit('/')
                        .next()
                        .unwrap_or("");
                    rows.push(row(&id, clip, name, "R2"));
                    self.cloud.insert(id, obj.key);
                }
            }
            answer(
                &pending.reply,
                200,
                json!({"videos":rows,"locked":locked,"next":self.after.as_ref().map(|p|&p.0)}),
            );
        } else if self.opening.as_ref().is_some_and(|p| p.id == id) {
            let pending = self.opening.take().unwrap();
            if reply.finished || reply.total == 0 {
                answer(&pending.reply, 502, json!({}));
                return;
            }
            let (tx, blocks) = mpsc::channel();
            let src =
                player::CloudSource::for_tv(id, pending.commands.clone(), blocks, reply.total);
            let mut playing = Playing::start(src, reply.total, &pending.reply);
            playing.remote = Some((pending, tx));
            self.playing = Some(playing);
        } else if let Some((_, tx)) = self.playing.as_ref().and_then(|a| a.remote.as_ref())
            && (reply.finished || reply.video.is_some() && tx.send(reply).is_err())
        {
            self.playing = None;
        }
    }

    fn expire(&mut self) {
        if self
            .pairing
            .as_ref()
            .is_some_and(|p| p.since.elapsed() > PAIR_TTL)
        {
            self.reject()
        }
        if self
            .playing
            .as_ref()
            .is_some_and(|p| p.access.elapsed() > Duration::from_secs(1800))
        {
            self.playing = None
        }
        for op in [&mut self.opening, &mut self.listing] {
            if op
                .as_ref()
                .is_some_and(|p| p.start.elapsed() > Duration::from_secs(181))
                && let Some(p) = op.take()
            {
                answer(&p.reply, 504, json!({}))
            }
        }
    }
    fn reject(&mut self) {
        self.rejected = self.pairing.take().map(|p| p.hash);
    }
}

fn local_id(item: &str, file: &std::path::Path) -> String {
    digest(format!("local:{item}:{}", file.display()))
}
fn row(id: &str, clip: Clip, name: &str, source: &str) -> Value {
    json!({"id":id,"title":clip.local_title(),"filename":name,"format":clip.format,"quality":clip.quality,"source":source})
}
fn pending(desk: &mut Desk, task: Value, reply: &Reply) -> Result<Pending> {
    let id = desk.send_cloud(task)?;
    Ok(Pending {
        id,
        reply: reply.clone(),
        commands: desk.engine.as_ref().context("session")?.commands.clone(),
        start: Instant::now(),
    })
}

impl Desk {
    pub fn tv_action(&mut self, action: Action) -> Result<()> {
        match action {
            Action::Start => self.tv = Some(Share::start(&self.folder, false)?),
            Action::Stop => self.tv = None,
            Action::Forget => {
                self.tv = None;
                self.folder.remove_private(FILE)?;
            }
            Action::Approve => {
                let tv = self.tv.as_mut().context("Active le partage.")?;
                let pair = tv
                    .pairing
                    .take()
                    .filter(|p| p.since.elapsed() < PAIR_TTL)
                    .context("Demande expirée.")?;
                tv.identity.paired = Some(pair.hash);
                if let Err(e) = self.folder.write_private(FILE, &tv.identity) {
                    tv.identity.paired = None;
                    return Err(e);
                }
            }
            Action::Reject => {
                if let Some(tv) = &mut self.tv {
                    tv.reject()
                }
            }
        }
        Ok(())
    }

    pub fn poll_tv(&mut self) -> bool {
        let Some(mut tv) = self.tv.take() else {
            return false;
        };
        let before = (tv.pairing.is_some(), tv.playing());
        tv.expire();
        while let Ok(req) = tv.rx.try_recv() {
            if tv.request(self, &req).is_err() {
                answer(&req.reply, 404, json!({}))
            }
        }
        let changed = before != (tv.pairing.is_some(), tv.playing());
        self.tv = Some(tv);
        changed
    }
}

#[cfg(test)]
mod tests;
