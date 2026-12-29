mod credentials;
mod storage;
use crate::protocol::{Command, Failure, Progress, Source};
use anyhow::{Context, Result, ensure};
use base64::{Engine, prelude::BASE64_STANDARD};
pub use credentials::Credentials;
use librqbit_core::{magnet::Magnet, torrent_metainfo::torrent_from_bytes};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
};
use storage::Location;

impl Failure {
    pub fn label(self) -> &'static str {
        match self {
            Self::DiskFull => "Disque plein",
            Self::Write => "Écriture impossible sur le disque",
            Self::Other => "Échec du transfert",
        }
    }

    pub fn message(error: &anyhow::Error) -> String {
        match Self::from_error(error) {
            Self::DiskFull => "Disque plein. Libère de l’espace, puis réessaie.".into(),
            _ => error.to_string(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Order {
    Country,
    Address,
    Operator,
    Received,
    #[default]
    Download,
    Upload,
}

#[derive(Default)]
pub struct Card {
    pub running: bool,
    pub expanded: bool,
    pub buffer_full: bool,
    pub eta_seconds: Option<u64>,
    pub peer_scroll: gpui::ScrollHandle,
    pub order: Order,
    pub reverse: bool,
    pub history: std::collections::VecDeque<u64>,
    pub previous_ratio: f32,
}

#[derive(Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub source: Source,
    // Resolved file names, including magnets. S3 paths include the torrent root.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud: Option<crate::cloud::Target>,
    pub paused: bool,
    pub finished: bool,
    pub total: u64,
    pub done: u64,
    // Pinned with the first folder allocation. Older entries used the system default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    destination: Option<PathBuf>,
    #[serde(default)]
    location: Option<Location>,
    #[cfg(windows)]
    #[serde(default)]
    legacy_layout: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    moving_to: Option<Location>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    #[serde(skip)]
    pub live: Option<Progress>,
    #[serde(skip)]
    pub card: Card,
    #[serde(skip)]
    pub videos: Option<Vec<PathBuf>>,
}

impl Item {
    fn new(id: String, name: Option<String>, source: Source, total: u64) -> Self {
        let name = display_name(name).unwrap_or_else(|| format!("Magnet · {}…", &id[..12]));
        Self {
            id,
            name,
            source,
            files: Vec::new(),
            cloud: None,
            paused: false,
            finished: false,
            total,
            done: 0,
            destination: None,
            location: None,
            #[cfg(windows)]
            legacy_layout: false,
            moving_to: None,
            failure: None,
            live: None,
            card: Card::default(),
            videos: None,
        }
    }

    pub fn from_magnet(raw: &str) -> Result<Self> {
        let raw = raw.trim();
        ensure!(
            raw.len() <= 65536 && raw.starts_with("magnet:?"),
            "Colle un lien qui commence par magnet:?xt=."
        );
        let url = url::Url::parse(raw)?;
        ensure!(
            !url.query_pairs().any(|(key, _)| key == "so"),
            "Les magnets avec sélection de fichiers ne sont pas pris en charge."
        );
        let m = Magnet::parse(raw).context("Lien magnet incorrect.")?;
        let id = m
            .as_id20()
            .context("Ce magnet doit contenir un hash BitTorrent v1.")?
            .as_string();
        Ok(Self::new(id, m.name, Source::Magnet(raw.into()), 0))
    }

    pub fn from_file(path: &Path) -> Result<Self> {
        ensure!(
            path.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("torrent")),
            "Choisis un fichier .torrent ou .ovpn."
        );
        let bytes = read_limited(path, crate::protocol::MAX_TORRENT as u64)?;
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned());
        Self::from_torrent(&bytes, name)
    }

    pub fn from_torrent(bytes: &[u8], fallback: Option<String>) -> Result<Self> {
        ensure!(
            bytes.len() <= crate::protocol::MAX_TORRENT,
            "Fichier trop volumineux."
        );
        let meta = torrent_from_bytes(bytes).context("Fichier .torrent illisible.")?;
        let info = meta.info.data;
        let size = info.piece_length as u64;
        let total = match (&info.files, info.length) {
            (Some(files), None) => files
                .iter()
                .try_fold(0u64, |s, f| s.checked_add(f.length))
                .context("Taille incorrecte.")?,
            (None, Some(len)) => len,
            _ => anyhow::bail!("Structure de torrent incorrecte."),
        };
        ensure!(
            size > 0
                && total > 0
                && info.pieces.as_ref().len() as u64 == total.div_ceil(size).saturating_mul(20),
            "Liste de pièces incorrecte."
        );
        let validated = info.validate().context("Contenu du torrent invalide.")?;
        ensure!(
            !validated.iter_file_details().any(|f| f.attrs().symlink),
            "Le torrent contient un lien symbolique."
        );
        let name = validated.name().map(|s| s.into_owned()).or(fallback);
        Ok(Self::new(
            meta.info_hash.as_string(),
            name,
            Source::Torrent(BASE64_STANDARD.encode(bytes)),
            total,
        ))
    }

    pub fn has_local_files(&self) -> bool {
        self.location.is_some() && self.cloud.as_ref().is_none_or(|t| t.local)
    }

    // Older entries predate the file manifest. Recover it from the torrent
    // itself, never by assuming everything in the directory belongs to us.
    pub fn removal_files(&self) -> Result<Vec<String>> {
        if !self.files.is_empty() {
            return Ok(self.files.clone());
        }
        let Source::Torrent(raw) = &self.source else {
            return Ok(Vec::new());
        };
        let bytes = BASE64_STANDARD.decode(raw)?;
        let meta = torrent_from_bytes(&bytes)?;
        ensure!(
            meta.info_hash.as_string() == self.id,
            "Torrent différent du transfert."
        );
        let multi = meta.info.data.files.is_some();
        let info = meta.info.data.validate()?;
        let include_root = self.cloud.is_some();
        #[cfg(windows)]
        let include_root = include_root || self.legacy_layout;
        let prefix = if multi && include_root {
            format!("{}/", info.name().context("Nom de dossier manquant.")?)
        } else {
            String::new()
        };
        Ok(info
            .iter_file_details()
            .filter(|f| !f.attrs().padding && !f.attrs().symlink)
            .map(|f| format!("{prefix}{}", f.filename.to_vec().join("/")))
            .collect())
    }

    pub fn active(&self) -> bool {
        !self.paused && !self.finished && self.failure.is_none()
    }

    pub fn fail(&mut self, reason: Failure) {
        self.failure = Some(reason);
        self.paused = true;
        self.idle();
    }

    pub fn ratio(&self) -> f32 {
        if self.total == 0 {
            0.
        } else {
            (self.done as f32 / self.total as f32).min(1.)
        }
    }

    pub fn idle(&mut self) {
        if !self.finished
            && let Some(target) = &self.cloud
            && !target.local
        {
            self.done = target.confirmed;
        }
        self.live = None;
        self.card = Card::default();
    }

    pub fn progress(&mut self, p: Progress) {
        self.card.previous_ratio = self.ratio();
        if self.card.history.len() == 36 {
            self.card.history.pop_front();
        }
        self.card.history.push_back(p.download);
        if let Some(name) = display_name(p.name.clone()) {
            self.name = name;
        }
        self.total = p.total;
        if !p.checking {
            self.done = p.done;
        }
        self.finished = p.finished;
        if self.finished {
            self.idle();
        } else {
            self.live = Some(p);
        }
    }
}

fn display_name(name: Option<String>) -> Option<String> {
    name.map(|n| {
        n.chars()
            .filter(|c| !c.is_control())
            .take(200)
            .collect::<String>()
    })
    .filter(|s| !s.trim().is_empty())
}

pub fn read_limited(path: &Path, max: u64) -> Result<Vec<u8>> {
    ensure!(path.is_file(), "Fichier introuvable.");
    let mut data = Vec::new();
    File::open(path)?.take(max + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= max, "Fichier trop volumineux.");
    Ok(data)
}

#[derive(Default, Serialize, Deserialize)]
pub struct Library {
    // A missing preference (including upgrades) must never bypass the VPN.
    #[serde(default)]
    pub direct: bool,
    #[serde(default)]
    pub limits: crate::limits::Settings,
    #[serde(default)]
    pub updates: crate::update::Settings,
    pub items: Vec<Item>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    destination: Option<PathBuf>,
    #[serde(default)]
    legacy_checked: bool,
    pub profile: Option<PathBuf>,
    #[serde(default)]
    pub profile_local: bool,
    #[serde(default)]
    pub profile_sha256: Option<String>,
}

pub struct Store {
    pub downloads: PathBuf,
    pub root: PathBuf,
    pub default_root: PathBuf,
    session_dirs: Vec<PathBuf>,
    legacy: PathBuf,
    folder: PathBuf,
    _lock: File,
}

fn private_dir(path: &Path) -> Result<()> {
    let mut dir = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
    dir.recursive(true).create(path)?;
    Ok(())
}

impl Store {
    pub fn open(home: &Path) -> Result<(Self, Library)> {
        #[cfg(not(windows))]
        let folder = home.join("Library/Application Support/Rottent");
        #[cfg(windows)]
        let folder = home.join("AppData/Local/Rottent");
        let documents = home.join("Documents");
        // Resolve redirected Windows Documents (including OneDrive), but never
        // escape the temporary homes used by tests.
        #[cfg(windows)]
        let documents = if dirs::home_dir().as_deref() == Some(home) {
            dirs::document_dir().unwrap_or(documents)
        } else {
            documents
        };
        let default_root = documents.join("Rotten");
        private_dir(&folder)?;
        let mut options = OpenOptions::new();
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        // Windows file locks require more than append-only access.
        let lock = options
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(folder.join("lock"))?;
        lock.try_lock().context("Rottent est déjà ouvert.")?;
        let path = folder.join("library.json");
        let mut library: Library = if path.try_exists()? {
            serde_json::from_reader(std::io::BufReader::new(File::open(path)?))
                .context("La bibliothèque est illisible. Le fichier d’origine est conservé.")?
        } else {
            Library {
                legacy_checked: true,
                ..Default::default()
            }
        };
        ensure!(
            library
                .items
                .iter()
                .all(|i| i.id.len() == 40 && i.id.bytes().all(|b| b.is_ascii_hexdigit())),
            "Identifiant de téléchargement incorrect."
        );
        for item in &mut library.items {
            item.idle();
        }
        let root = library
            .destination
            .clone()
            .unwrap_or_else(|| default_root.clone());
        Ok((
            Self {
                downloads: root.join("En cours"),
                root,
                default_root,
                session_dirs: Vec::new(),
                legacy: home.join("Downloads/Rottent"),
                folder,
                _lock: lock,
            },
            library,
        ))
    }

    pub(crate) fn state_dir(&self) -> &std::path::Path {
        &self.folder
    }

    pub fn save(&self, library: &Library) -> Result<()> {
        let mut tmp = tempfile::NamedTempFile::new_in(&self.folder)?;
        let mut writer = BufWriter::new(tmp.as_file_mut());
        serde_json::to_writer(&mut writer, library)?;
        writer.flush()?;
        drop(writer);
        tmp.as_file().sync_all()?;
        tmp.persist(self.folder.join("library.json"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direct_mode_is_opt_in_and_persists_across_restarts() {
        let old: Library = serde_json::from_str(r#"{"items":[],"profile":null}"#).unwrap();
        assert!(!old.direct);
        let home = tempfile::tempdir().unwrap();
        for direct in [true, false] {
            let (store, mut library) = Store::open(home.path()).unwrap();
            library.direct = direct;
            store.save(&library).unwrap();
            drop(store);
            assert_eq!(Store::open(home.path()).unwrap().1.direct, direct);
        }
    }

    #[test]
    fn library_lock_survives_atomic_saves() {
        let home = tempfile::tempdir().unwrap();
        let (store, mut library) = Store::open(home.path()).unwrap();
        store.save(&library).unwrap();
        library.items.push(
            Item::from_magnet("magnet:?xt=urn:btih:1966fc4eb9eea95a466dc4d1460ceb6d0e63b2bf")
                .unwrap(),
        );
        store.save(&library).unwrap();
        assert!(Store::open(home.path()).is_err());
        drop(store);
        assert_eq!(Store::open(home.path()).unwrap().1.items.len(), 1);
    }

    #[test]
    fn offline_magnets() {
        let url = "magnet:?xt=urn:btih:1966fc4eb9eea95a466dc4d1460ceb6d0e63b2bf&dn=Un+test";
        assert_eq!(Item::from_magnet(url).unwrap().name, "Un test");
        assert!(Item::from_magnet(&format!("{url}&%73o=0-999999999")).is_err());
        assert!(Item::from_magnet("https://example.org").is_err());
        assert!(Item::from_magnet("magnet:?xt=urn:btih:nope").is_err());
    }
}
