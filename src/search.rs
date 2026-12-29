pub mod art;
mod feed;
#[path = "../worker/src/fetch.rs"]
mod fetch;

use crate::{
    engine::Engine,
    model::{Item, Store},
    protocol::{Command, WebResponse},
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use serde::{Deserialize, Serialize};
use std::{
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};
use url::{Host, Url};
use zeroize::Zeroizing;

const FILE: &str = "indexers.json";
pub const MAX_SOURCES: usize = 8;
const MAX_CONFIG: u64 = 512 * 1024;
const OFFLINE: &str =
    "Connecte le VPN ou active la connexion directe pour accéder à cette source distante.";

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Torznab,
    Rss,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Torznab => "Torznab",
            Self::Rss => "RSS",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Indexer {
    pub name: String,
    pub kind: Kind,
    pub endpoint: Zeroizing<String>,
    pub key: Zeroizing<String>,
}

impl Indexer {
    pub fn new(name: &str, kind: Kind, endpoint: &str, key: &str) -> Result<Self> {
        let endpoint = endpoint.trim();
        ensure!(endpoint.len() <= 8192, "URL trop longue.");
        let mut url = Url::parse(endpoint).context("Renseigne l’URL complète de la source.")?;
        validate(&url)?;
        url.set_fragment(None);
        let mut secret = String::new();
        if kind == Kind::Torznab {
            // Jackett also copies links ending at /torznab.
            let path = url.path().trim_end_matches('/');
            if path.ends_with("/torznab") && !path.ends_with("/api/torznab") {
                url.path_segments_mut().unwrap().pop_if_empty().push("api");
            }
            let mut params = Vec::new();
            for (k, v) in url.query_pairs() {
                match k.to_ascii_lowercase().as_str() {
                    "apikey" => secret = v.into_owned(),
                    "q" | "t" | "limit" | "offset" | "o" => (),
                    _ => params.push((k.into_owned(), v.into_owned())),
                }
            }
            url.set_query(None);
            if !params.is_empty() {
                url.query_pairs_mut().extend_pairs(params);
            }
            if !key.trim().is_empty() {
                secret = key.trim().to_owned();
            }
            ensure!(
                secret.len() <= 2048 && !secret.contains(char::is_control),
                "Clé API invalide."
            );
        }
        ensure!(url.as_str().len() <= 8192, "URL trop longue.");
        let name = match name.trim() {
            "" => url.host_str().unwrap(),
            other => other,
        };
        ensure!(
            name.chars().count() <= 48 && !name.contains(char::is_control),
            "Utilise un nom de 48 caractères maximum."
        );
        Ok(Self {
            name: name.into(),
            kind,
            endpoint: url.to_string().into(),
            key: secret.into(),
        })
    }

    fn url(&self, query: &str) -> Result<Url> {
        let mut url = Url::parse(&self.endpoint)?;
        if self.kind == Kind::Torznab {
            // Older profiles may store the API root or a Jackett-style suffix.
            if matches!(url.host_str(), Some("c411.org" | "c411.tw"))
                && matches!(
                    url.path().trim_end_matches('/'),
                    "/api" | "/api/torznab/api"
                )
            {
                url.set_path("/api/torznab");
            }
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("t", "search").append_pair("limit", "100");
            if !query.is_empty() {
                pairs.append_pair("q", query);
            }
            if !self.key.is_empty() {
                pairs.append_pair("apikey", &self.key);
            }
        }
        Ok(url)
    }

    pub fn local(&self) -> bool {
        Url::parse(&self.endpoint).is_ok_and(|url| local(&url))
    }
}

impl Store {
    pub fn indexers(&self) -> Result<Vec<Indexer>> {
        let sources: Vec<Indexer> = self.read_private(FILE, MAX_CONFIG)?.unwrap_or_default();
        ensure!(sources.len() <= MAX_SOURCES, "Trop de sources.");
        sources
            .into_iter()
            .map(|s| Indexer::new(&s.name, s.kind, &s.endpoint, &s.key))
            .collect()
    }

    pub fn save_indexers(&self, sources: &[Indexer]) -> Result<()> {
        ensure!(
            sources.len() <= MAX_SOURCES,
            "Limite de {MAX_SOURCES} sources atteinte."
        );
        self.write_private(FILE, &sources)
            .context("Impossible d’enregistrer indexers.json.")
    }
}

// Never perform host DNS resolution for an indexer. A feed cannot make the
// desktop fetch from a different local service, including via a redirect.
pub(crate) fn local(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain("localhost")) => true,
        Some(Host::Ipv4(ip)) => ip.is_loopback() || ip.is_private(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    }
}

fn validate(url: &Url) -> Result<()> {
    ensure!(
        url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
            && matches!(url.scheme(), "http" | "https"),
        "Utilise une URL HTTP ou HTTPS sans identifiants intégrés."
    );
    ensure!(
        local(url) || url.scheme() == "https",
        "Utilise HTTPS en dehors du réseau local."
    );
    ensure!(url.as_str().len() <= 32768, "URL trop longue.");
    Ok(())
}

fn allowed(base: &Url, url: &Url) -> Result<()> {
    validate(url)?;
    ensure!(
        !local(url) || url.origin() == base.origin(),
        "Lien vers un autre service local bloqué."
    );
    Ok(())
}

#[derive(Clone)]
pub struct Hit {
    pub source: usize,
    pub title: String,
    pub media: art::Media,
    pub size: Option<u64>,
    pub seeds: Option<u64>,
    pub leeches: Option<u64>,
    pub hash: Option<String>,
    pub link: Url,
}

impl Hit {
    pub fn duplicate(&self, other: &Self) -> bool {
        self.link == other.link || (self.hash.is_some() && self.hash == other.hash)
    }

    pub fn item(&self, download: Download) -> Result<Item> {
        let item = match download {
            Download::Torrent(data) => Item::from_torrent(&data, Some(self.title.clone()))
                .map_err(|_| {
                    anyhow::anyhow!("La réponse ne contient pas de fichier .torrent valide.")
                })?,
            Download::Magnet(url) => {
                let mut item = Item::from_magnet(&url)
                    .map_err(|_| anyhow::anyhow!("Lien magnet v1 invalide."))?;
                if item.name.starts_with("Magnet · ") {
                    item.name.clone_from(&self.title);
                }
                item
            }
        };
        ensure!(
            self.hash.as_ref().is_none_or(|hash| hash == &item.id),
            "Ce téléchargement ne correspond pas au résultat choisi."
        );
        Ok(item)
    }
}

pub enum Download {
    Magnet(String),
    Torrent(Vec<u8>),
}

pub enum Outcome {
    Results(Vec<Hit>),
    Added(Download),
    Picture(std::sync::Arc<gpui::RenderImage>),
}

pub enum Task {
    Feed(String),
    Download(Url),
    Picture(Url),
}

pub struct Job {
    pub id: u64,
    pub source: usize,
    pub reply: Option<Sender<WebResponse>>,
    pub result: Receiver<Result<Outcome>>,
}

impl Job {
    pub fn spawn(
        id: u64,
        source: usize,
        indexer: Indexer,
        task: Task,
        engine: Option<&Engine>,
    ) -> Self {
        let commands = engine.filter(|e| e.ready).map(|e| e.commands.clone());
        let (reply, responses) = mpsc::channel();
        let (tx, result) = mpsc::channel();
        thread::spawn(move || {
            let remote = |url: &Url, torrent| {
                let engine = commands.as_ref().context(OFFLINE)?;
                ensure!(
                    !matches!(responses.try_recv(), Err(mpsc::TryRecvError::Disconnected)),
                    "Requête annulée."
                );
                engine
                    .send(Command::Fetch {
                        request: id,
                        url: url.to_string(),
                        torrent,
                    })
                    .map_err(|_| anyhow::anyhow!(OFFLINE))?;
                responses
                    .recv_timeout(Duration::from_secs(36))
                    .context("La connexion a été interrompue ou la source ne répond pas.")
            };
            let _ = tx.send(execute(source, &indexer, task, remote));
        });
        Self {
            id,
            source,
            reply: Some(reply),
            result,
        }
    }
}

fn execute(
    source: usize,
    indexer: &Indexer,
    task: Task,
    remote: impl Fn(&Url, bool) -> Result<WebResponse>,
) -> Result<Outcome> {
    let base = Url::parse(&indexer.endpoint)?;
    match task {
        Task::Feed(query) => {
            let mut url = indexer.url(&query)?;
            let data = fetch_bytes(&base, &mut url, false, remote)?;
            let filter = if indexer.kind == Kind::Rss {
                &query[..]
            } else {
                ""
            };
            Ok(Outcome::Results(feed::parse(source, &url, &data, filter)?))
        }
        Task::Download(mut url) => {
            let data = fetch_bytes(&base, &mut url, true, remote)?;
            if let Ok(raw) = std::str::from_utf8(&data)
                && raw.trim().starts_with("magnet:?")
            {
                return Ok(Outcome::Added(Download::Magnet(raw.trim().into())));
            }
            Ok(Outcome::Added(Download::Torrent(data)))
        }
        Task::Picture(mut url) => {
            allowed(&base, &url)?;
            // A public image provider cannot redirect back to a local indexer.
            let data = fetch_bytes(&url.clone(), &mut url, false, remote)?;
            Ok(Outcome::Picture(art::thumbnail(data)?))
        }
    }
}

fn fetch_bytes(
    base: &Url,
    url: &mut Url,
    torrent: bool,
    remote: impl Fn(&Url, bool) -> Result<WebResponse>,
) -> Result<Vec<u8>> {
    for _ in 0..5 {
        if torrent && url.scheme() == "magnet" {
            return Ok(url.as_str().as_bytes().to_vec());
        }
        allowed(base, url)?;
        let response = if local(url) {
            let client =
                reqwest::Client::builder().redirect_policy(reqwest::redirect::Policy::none());
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(fetch::get(client, url.as_str(), torrent))
        } else {
            remote(url, torrent)?
        };
        match response {
            WebResponse::Redirect(location) => {
                *url = url.join(&location).context("Redirection invalide.")?;
            }
            WebResponse::Data(encoded) => {
                return BASE64_STANDARD
                    .decode(encoded)
                    .context("Réponse illisible.");
            }
            WebResponse::Status(401 | 403) => {
                bail!("Accès refusé. Vérifie la clé API ou le lien privé.")
            }
            WebResponse::Status(429) => bail!("Trop de requêtes. Réessaie plus tard."),
            WebResponse::Status(code) => bail!("La source a répondu HTTP {code}."),
            WebResponse::Timeout => bail!("La source a mis trop de temps à répondre."),
            WebResponse::TooLarge => bail!("La réponse dépasse la taille autorisée."),
            WebResponse::Unavailable => {
                bail!("Source inaccessible. Vérifie l’adresse et la connexion.")
            }
        }
    }
    bail!("Trop de redirections.")
}

#[cfg(test)]
mod tests;
