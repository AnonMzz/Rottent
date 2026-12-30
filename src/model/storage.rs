// The UI owns filesystem names. Engines get only one pre-created directory
// under "En cours", never a user-controlled absolute path or a completed file.
use super::{Command, Item, Library, Store, private_dir};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

const FINISHED: &str = "Terminés";
const ARCHIVE: &str = "Archives";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) enum Location {
    Working(String),
    Finished(String),
}

fn valid_name(name: &str) -> bool {
    let base = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(
        base.as_str(),
        "AUX" | "NUL" | "CON" | "PRN" | "CONIN$" | "CONOUT$"
    ) || (base.starts_with("COM") || base.starts_with("LPT"))
        && matches!(
            &base[3..],
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
        );
    !reserved
        && !name.is_empty()
        && name.len() <= 200
        && !name.starts_with(['.', ' '])
        && !name.ends_with(['.', ' '])
        && !name.contains(illegal)
}

fn illegal(c: char) -> bool {
    c.is_control()
        || "<>:\"/\\|?*".contains(c)
        || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn title(raw: &str) -> String {
    // Drop a known file extension, but preserve versions such as "Debian 13.2".
    let raw = raw.trim();
    let raw = match raw.rsplit_once('.') {
        Some((stem, ext))
            if matches!(
                ext.to_ascii_lowercase().as_str(),
                "iso"
                    | "img"
                    | "dmg"
                    | "app"
                    | "pkg"
                    | "bundle"
                    | "exe"
                    | "msi"
                    | "zip"
                    | "7z"
                    | "rar"
                    | "tar"
                    | "gz"
                    | "xz"
                    | "mp4"
                    | "m4v"
                    | "mkv"
                    | "avi"
                    | "mov"
                    | "webm"
                    | "mp3"
                    | "flac"
                    | "wav"
                    | "ogg"
                    | "pdf"
                    | "epub"
                    | "bin"
                    | "torrent"
            ) =>
        {
            stem
        }
        _ => raw,
    };
    let mut name = raw
        .replace(illegal, " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    name.truncate(name.floor_char_boundary(144));
    let name = name.trim_matches(['.', ' ']);
    if !valid_name(name) || name.starts_with("Magnet · ") || hash_name(name) {
        "Téléchargement".to_owned()
    } else {
        name.to_owned()
    }
}

fn hash_name(name: &str) -> bool {
    name.len() == 40 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

fn directory(path: &Path) -> Result<bool> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        meta.is_dir() && !meta.is_symlink(),
        "Dossier de stockage invalide ou lien symbolique."
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Reject junctions and symlinks, but allow ordinary OneDrive placeholders.
        if meta.file_attributes() & 0x400 != 0 {
            ensure!(
                fs::read_link(path).is_err(),
                "Jonction de stockage refusée."
            );
        }
    }
    Ok(true)
}

fn create_dir(path: &Path) -> Result<()> {
    if !directory(path)? {
        private_dir(path)?;
        ensure!(directory(path)?, "Dossier de stockage indisponible.");
    }
    Ok(())
}

fn next_name(parent: &Path, label: &str) -> Result<String> {
    let base = title(label);
    for n in 1..=100_000 {
        let name = if n == 1 {
            base.clone()
        } else {
            format!("{base} ({n})")
        };
        // Also count files, broken links and folders outside the library.
        match fs::symlink_metadata(parent.join(&name)) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(name),
            Err(e) => return Err(e.into()),
            Ok(_) => {}
        }
    }
    anyhow::bail!("Trop de dossiers homonymes.")
}

// A collision between picking the name and renaming must never overwrite
// another transfer. A cross-volume move fails with the source intact.
fn move_dir(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?;
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let (src, dst) = (wide(from), wide(to));
        // SAFETY: both paths are NUL-terminated, live UTF-16 buffers. MoveFileW
        // does not replace an existing destination.
        if unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileW(src.as_ptr(), dst.as_ptr()) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

impl Store {
    pub fn multiple_volumes(&self) -> bool {
        self.session_dirs.len() > 1
    }

    pub fn restore_dir(&self) -> Result<tempfile::TempDir> {
        self.ensure_downloads()?;
        ensure!(
            self.session_dirs.first() == Some(&self.downloads.canonicalize()?),
            "Relance la connexion avant de télécharger."
        );
        Ok(tempfile::Builder::new()
            .prefix(".rottent-")
            .tempdir_in(&self.downloads)?)
    }

    fn received_file(&self, dir: &tempfile::TempDir) -> Result<(PathBuf, u64)> {
        self.ensure_downloads()?;
        let source = dir.path().join("data");
        ensure!(
            dir.path().parent() == Some(&self.downloads) && directory(dir.path())?,
            "Dossier de réception invalide."
        );
        let metadata = fs::symlink_metadata(&source)?;
        ensure!(metadata.is_file(), "Fichier reçu invalide.");
        Ok((source, metadata.len()))
    }

    pub fn finish_restore(&self, dir: tempfile::TempDir, key: &str) -> Result<PathBuf> {
        let (source, _) = self.received_file(&dir)?;
        let leaf = key.rsplit('/').next().unwrap_or("");
        let name = if valid_name(leaf) {
            leaf.to_owned()
        } else {
            title(leaf)
        };
        let parent = self.root.join(FINISHED);
        let target = parent.join(next_name(&parent, &name)?);
        if name != "data" {
            move_dir(&source, &dir.path().join(&name))?;
        }
        move_dir(dir.path(), &target)?;
        Ok(target.join(name))
    }

    pub fn valid_copy_path(name: &str) -> bool {
        // Hidden files are allowed inside a transfer. Empty components,
        // traversal and platform-reserved names are never valid.
        name.split('/')
            .all(|part| valid_name(part.trim_start_matches('.')))
    }

    pub fn stage_copy_file(&self, dir: &tempfile::TempDir, name: &str) -> Result<u64> {
        let (source, size) = self.received_file(dir)?;
        ensure!(
            Self::valid_copy_path(name),
            "Chemin S3 incompatible avec le disque."
        );
        // Match the native S3 + disk layout: the transfer folder replaces
        // the torrent root. Keep the engine's next "data" slot separate.
        let relative = name.split_once('/').map_or(name, |(_, path)| path);
        let mut target = dir.path().join("files");
        for part in relative.split('/') {
            create_dir(&target)?;
            target.push(part);
        }
        move_dir(&source, &target).context(
            "Impossible de ranger ce fichier. Vérifie son nom et les éventuels doublons.",
        )?;
        Ok(size)
    }

    pub fn finish_copy(
        &self,
        library: &mut Library,
        i: usize,
        dir: &tempfile::TempDir,
        files: Vec<String>,
    ) -> Result<PathBuf> {
        let item = &mut library.items[i];
        let staged = dir.path().join("files");
        ensure!(
            item.finished
                && item.location.is_none()
                && item.moving_to.is_none()
                && item.cloud.as_ref().is_some_and(|t| !t.local)
                && dir.path().parent() == Some(&self.downloads)
                && directory(dir.path())?
                && directory(&staged)?,
            "La destination de ce transfert a changé."
        );
        let parent = self.root.join(FINISHED);
        let name = next_name(&parent, &item.name)?;
        let target = parent.join(&name);
        move_dir(&staged, &target).context("Impossible de placer la copie dans « Terminés ».")?;
        item.location = Some(Location::Finished(name));
        item.destination.clone_from(&library.destination);
        item.cloud.as_mut().unwrap().local = true;
        item.files = files;
        item.videos = None;
        self.save(library).with_context(|| {
            format!(
                "Copie enregistrée dans {}, mais la bibliothèque n’a pas pu être sauvegardée.",
                target.display()
            )
        })?;
        Ok(target)
    }

    pub fn ensure_downloads(&self) -> Result<()> {
        self.ensure_root(&self.root)
    }

    fn ensure_root(&self, root: &Path) -> Result<()> {
        // Never recreate a missing external volume as a local folder.
        if root == self.default_root {
            create_dir(root).context("Impossible d’ouvrir Documents/Rotten.")?;
        } else {
            ensure!(
                root.is_absolute() && directory(root)?,
                "Destination indisponible. Rebranche le disque ou choisis un autre dossier."
            );
        }
        create_dir(&root.join("En cours"))
            .context("Impossible d’ouvrir le dossier « En cours ».")?;
        create_dir(&root.join(FINISHED)).context("Impossible d’ouvrir le dossier « Terminés ».")
    }

    fn item_root<'a>(&'a self, item: &'a Item) -> &'a Path {
        if item.location.is_none() && item.moving_to.is_none() {
            &self.root
        } else {
            item.destination.as_deref().unwrap_or(&self.default_root)
        }
    }

    pub fn set_destination(&mut self, library: &mut Library, root: PathBuf) -> Result<()> {
        if root == self.root {
            return Ok(());
        }
        ensure!(
            library.legacy_checked,
            "Termine la migration des anciens transferts avant de changer de dossier."
        );
        // A working directory can be renamed as soon as its transfer ends.
        // Never put another destination inside it.
        if root.exists() {
            let selected = root.canonicalize()?;
            let known = std::iter::once(self.root.as_path())
                .chain(
                    library
                        .items
                        .iter()
                        .filter(|item| item.location.is_some())
                        .map(|item| self.item_root(item)),
                )
                .collect::<std::collections::HashSet<_>>();
            for existing in known {
                if let Ok(working) = existing.join("En cours").canonicalize() {
                    ensure!(
                        !selected.starts_with(working),
                        "Choisis un dossier en dehors des transferts en cours."
                    );
                }
            }
        }
        self.ensure_root(&root)?;
        let downloads = root.join("En cours");
        for dir in [&downloads, &root.join(FINISHED)] {
            tempfile::tempfile_in(dir)
                .context("Écriture impossible dans ce dossier. Vérifie les autorisations.")?;
        }
        let previous = library.destination.take();
        library.destination = (root != self.default_root).then(|| root.clone());
        if let Err(e) = self.save(library) {
            library.destination = previous;
            return Err(e.context("Impossible d’enregistrer le dossier de destination."));
        }
        self.root = root;
        self.downloads = downloads;
        self.session_dirs.clear();
        Ok(())
    }

    // Keep these indices stable for the whole session, including after a
    // torrent is removed or finishes. Never share completed files with the guest.
    pub fn prepare_session(&mut self, library: &Library) -> Result<Vec<PathBuf>> {
        self.ensure_downloads()?;
        let mut dirs = vec![self.downloads.canonicalize()?];
        for item in &library.items {
            if !item.finished && matches!(item.location, Some(Location::Working(_))) {
                let root = self.item_root(item);
                let dir = root.join("En cours");
                if root.is_absolute()
                    && directory(root).unwrap_or(false)
                    && directory(&dir).unwrap_or(false)
                    && let Ok(path) = dir.canonicalize()
                    && !dirs.contains(&path)
                {
                    dirs.push(path);
                }
            }
        }
        self.session_dirs.clone_from(&dirs);
        Ok(dirs)
    }

    fn path(root: &Path, location: &Location) -> Result<PathBuf> {
        let (parent, name) = match location {
            Location::Working(n) => (root.join("En cours"), n),
            Location::Finished(n) => (root.join(FINISHED), n),
        };
        ensure!(
            valid_name(name),
            "Nom de dossier invalide dans la bibliothèque."
        );
        Ok(parent.join(name))
    }

    // Never scan the fallback destination or unfinished torrent directories.
    pub fn video_dir(&self, item: &Item) -> Option<PathBuf> {
        if item.finished
            && item.cloud.as_ref().is_none_or(|t| t.local)
            && let Some(loc @ Location::Finished(_)) = &item.location
        {
            return Self::path(self.item_root(item), loc).ok();
        }
        None
    }

    pub fn videos(dir: PathBuf) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        if !dir.is_absolute()
            || !dir
                .ancestors()
                .take(3)
                .all(|p| directory(p).unwrap_or(false))
        {
            return paths;
        }
        let mut queue = vec![dir.clone()];
        while let Some(folder) = queue.pop() {
            let Ok(entries) = fs::read_dir(folder) else {
                continue;
            };
            for entry in entries.flatten() {
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                let path = entry.path();
                if kind.is_dir() && directory(&path).unwrap_or(false) {
                    queue.push(path)
                } else if kind.is_file()
                    && crate::cinema::Clip::from_name(&entry.file_name().to_string_lossy())
                        .is_some()
                    && let Ok(relative) = path.strip_prefix(&dir)
                {
                    paths.push(relative.to_owned())
                }
            }
        }
        paths.sort();
        paths
    }

    pub fn video_path(&self, item: &Item, index: usize) -> Result<PathBuf> {
        let dir = self
            .video_dir(item)
            .context("Dossier vidéo indisponible.")?;
        let file = item
            .videos
            .as_ref()
            .and_then(|v| v.get(index))
            .context("Vidéo introuvable.")?;
        let path = dir.join(file);
        ensure!(
            dir.ancestors()
                .take(3)
                .all(|p| directory(p).unwrap_or(false))
                && path.parent().is_some_and(|p| p
                    .ancestors()
                    .take_while(|p| *p != dir)
                    .all(|p| directory(p).unwrap_or(false)))
                && fs::symlink_metadata(&path).is_ok_and(|m| m.is_file())
                && path.canonicalize()?.starts_with(dir.canonicalize()?),
            "La vidéo a été déplacée ou supprimée."
        );
        Ok(path)
    }

    pub fn open_path(&self, item: Option<&Item>) -> Result<PathBuf> {
        if let Some(item) = item
            && let Some(loc) = &item.location
        {
            let root = self.item_root(item);
            let path = Self::path(root, loc)?;
            ensure!(
                root.is_absolute()
                    && directory(root)?
                    && directory(path.parent().unwrap())?
                    && directory(&path)?,
                "Ce dossier a été déplacé ou supprimé, ou le disque est déconnecté."
            );
            return Ok(path);
        }
        self.ensure_downloads()?;
        Ok(self.root.clone())
    }

    // Save the chosen folder before the engine receives Start. A magnet may
    // change its display name once metadata arrives, including after a restart.
    pub fn start(&self, library: &mut Library, index: usize) -> Result<Command> {
        ensure!(
            library.items[index].cloud.is_none(),
            "Transfert géré par S3."
        );
        let (name, volume) = self.allocate(library, index)?;
        let item = &library.items[index];
        Ok(Command::Start {
            id: item.id.clone(),
            source: item.source.clone(),
            directory: name,
            volume,
            #[cfg(windows)]
            legacy: item.legacy_layout,
        })
    }

    pub fn allocate(&self, library: &mut Library, index: usize) -> Result<(String, Option<usize>)> {
        let item = &library.items[index];
        ensure!(
            library.legacy_checked && item.moving_to.is_none(),
            "Migration incomplète. Vérifie les dossiers puis relance Rottent."
        );
        ensure!(
            item.cloud.as_ref().is_none_or(|t| t.local),
            "Un transfert S3 ne peut pas écrire dans un dossier local."
        );
        ensure!(!item.finished, "Ce transfert est déjà terminé.");
        let root = self.item_root(item);
        self.ensure_root(root)?;
        let downloads = root.join("En cours");
        let volume = if self.session_dirs.is_empty() {
            None
        } else {
            let dir = downloads.canonicalize()?;
            let index = self.session_dirs.iter().position(|v| v == &dir).context(
                "Rebranche le disque puis relance la connexion pour reprendre ce transfert.",
            )?;
            (self.session_dirs.len() > 1).then_some(index)
        };
        let name = match &item.location {
            None => {
                let name = next_name(&downloads, &item.name)?;
                let dir = downloads.join(&name);
                fs::create_dir(&dir)?;
                library.items[index]
                    .destination
                    .clone_from(&library.destination);
                library.items[index].location = Some(Location::Working(name.clone()));
                if let Err(e) = self.save(library) {
                    library.items[index].location = None;
                    library.items[index].destination = None;
                    let _ = fs::remove_dir(dir);
                    return Err(e);
                }
                name
            }
            Some(loc @ Location::Working(name)) => {
                let path = Self::path(root, loc)?;
                ensure!(
                    directory(&path)?,
                    "Dossier en cours introuvable. Restaure-le avant la reprise."
                );
                name.clone()
            }
            Some(Location::Finished(_)) => anyhow::bail!("Ce transfert est déjà classé."),
        };
        Ok((name, volume))
    }

    fn source_path(&self, item: &Item) -> Result<PathBuf> {
        match &item.location {
            Some(loc) => Self::path(self.item_root(item), loc),
            None => {
                ensure!(
                    hash_name(&item.id) && directory(&self.legacy)?,
                    "Ancien dossier inaccessible."
                );
                Ok(self.legacy.join(&item.id))
            }
        }
    }

    // Journal the two sides of the atomic rename in library.json, so a crash
    // between the filesystem operation and saving the queue is recoverable.
    fn relocate(&self, library: &mut Library, i: usize) -> Result<()> {
        let item = &library.items[i];
        let root = self.item_root(item);
        self.ensure_root(root)?;
        let src = self.source_path(item)?;
        if let Some(target) = &item.moving_to {
            let dst = Self::path(root, target)?;
            if !directory(&src)? {
                ensure!(directory(&dst)?, "Dossier déplacé introuvable.");
                let item = &mut library.items[i];
                item.location = item.moving_to.take();
                return self.save(library);
            }
        }
        ensure!(directory(&src)?, "Dossier du transfert introuvable.");
        let to = if item.finished {
            Location::Finished(next_name(&root.join(FINISHED), &item.name)?)
        } else {
            Location::Working(next_name(&root.join("En cours"), &item.name)?)
        };
        let dst = Self::path(root, &to)?;
        if library.items[i].location.is_none() {
            library.items[i]
                .destination
                .clone_from(&library.destination);
        }
        #[cfg(windows)]
        if library.items[i].location.is_none() {
            library.items[i].legacy_layout = true;
        }
        library.items[i].moving_to = Some(to);
        self.save(library)?;
        move_dir(&src, &dst).context("Déplacement impossible. Les fichiers restent à leur emplacement actuel. Ferme les fichiers ouverts puis relance Rottent.")?;
        let item = &mut library.items[i];
        item.location = item.moving_to.take();
        self.save(library)
    }

    pub fn finish(&self, library: &mut Library, i: usize) -> Result<()> {
        ensure!(
            library.items[i].finished,
            "Le transfert est encore en cours."
        );
        if matches!(library.items[i].location, Some(Location::Working(_))) {
            self.relocate(library, i)?;
        }
        Ok(())
    }

    pub fn organize(&self, library: &mut Library) -> Result<()> {
        for i in 0..library.items.len() {
            if library.items[i].moving_to.is_some() {
                self.relocate(library, i)?;
            }
            if library.items[i].finished {
                self.finish(library, i)?;
            }
        }
        if library.legacy_checked {
            return Ok(());
        }
        if directory(&self.legacy).context(
            "Autorise la lecture de Téléchargements pour récupérer tes anciens transferts.",
        )? {
            for i in 0..library.items.len() {
                let item = &library.items[i];
                if item.cloud.is_none()
                    && item.location.is_none()
                    && directory(&self.legacy.join(&item.id))?
                {
                    self.relocate(library, i)?;
                }
            }
            // Removed cards leave their files on disk. Archive only actual
            // old hash directories. Never add them back to the download queue.
            for entry in fs::read_dir(&self.legacy)? {
                let entry = entry?;
                let key = entry.file_name().to_string_lossy().into_owned();
                if !hash_name(&key)
                    || !entry.file_type()?.is_dir()
                    || library
                        .items
                        .iter()
                        .any(|i| i.id.eq_ignore_ascii_case(&key))
                {
                    continue;
                }
                let src = entry.path();
                if !directory(&src)? {
                    continue;
                }
                let mut children = fs::read_dir(&src)?
                    .filter_map(|e| e.ok().map(|e| e.file_name()))
                    .filter(|n| !n.to_string_lossy().starts_with('.'));
                let one = children.next();
                let label = one.filter(|_| children.next().is_none());
                let label = label
                    .as_deref()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Ancien téléchargement");
                self.ensure_downloads()?;
                let archive = self.root.join(ARCHIVE);
                create_dir(&archive)?;
                move_dir(&src, &archive.join(next_name(&archive, label)?))?;
            }
        }
        library.legacy_checked = true;
        self.save(library)
    }
}

#[cfg(test)]
mod tests;

// Validate the entire manifest before unlinking anything. Never recursively
// delete a directory, even one that Rottent allocated for this transfer.
pub(crate) struct LocalRemoval {
    base: PathBuf,
    files: Vec<String>,
}

impl Store {
    pub fn local_removal(&self, library: &Library, index: usize) -> Result<LocalRemoval> {
        let item = &library.items[index];
        ensure!(
            item.has_local_files() && item.moving_to.is_none(),
            "Emplacement local indisponible."
        );
        let root = self.item_root(item);
        let base = Self::path(root, item.location.as_ref().unwrap())?;
        ensure!(
            root.is_absolute() && directory(root)?,
            "Rebranche le disque de destination."
        );
        directory(base.parent().unwrap())?;
        directory(&base)?;
        for (i, other) in library.items.iter().enumerate() {
            if i == index {
                continue;
            }
            let other_root = self.item_root(other);
            for loc in other.location.iter().chain(&other.moving_to) {
                let path = Self::path(other_root, loc)?;
                ensure!(
                    !path.starts_with(&base) && !base.starts_with(path),
                    "Dossier partagé avec un autre transfert."
                );
            }
        }
        let mut files = item.transfer_files()?;
        if files.is_empty()
            && item.finished
            && item.total > 0
            && valid_name(&item.name)
            && fs::symlink_metadata(base.join(&item.name))
                .is_ok_and(|m| m.is_file() && m.len() == item.total)
        {
            files.push(item.name.clone());
        }
        if files.is_empty() && directory(&base)? {
            ensure!(
                fs::read_dir(&base)?.next().is_none(),
                "Ce magnet n’a pas encore de liste de fichiers. Vérifie son dossier avant de le retirer."
            );
        }
        if let Some(target) = &item.cloud {
            if !item.finished {
                files.truncate(target.completed.saturating_add(1));
            }
            for path in &mut files {
                ensure!(
                    !path.split('/').any(|p| matches!(p, "" | "." | "..")),
                    "Chemin de fichier invalide."
                );
                if let Some((_, child)) = path.split_once('/') {
                    *path = child.to_owned();
                }
            }
            if !item.finished && hash_name(&item.id) {
                files.push(format!(".rottent-{}.partial", item.id));
            }
        }
        #[cfg(windows)]
        if item.cloud.is_none() && !item.finished {
            for name in &mut files {
                if !base.join(&*name).exists() {
                    name.push_str(".part");
                }
            }
        }
        Ok(LocalRemoval { base, files })
    }
}

impl LocalRemoval {
    fn check(&self, name: &str) -> Result<Option<PathBuf>> {
        let mut path = self.base.clone();
        let mut parts = name.split('/').peekable();
        while let Some(part) = parts.next() {
            ensure!(
                !matches!(part, "" | "." | "..") && !part.contains(['\\', '\0', ':']),
                "Chemin de fichier invalide."
            );
            path.push(part);
            if parts.peek().is_some() && !directory(&path)? {
                return Ok(None);
            }
        }
        match fs::symlink_metadata(&path) {
            Ok(m) => {
                ensure!(
                    m.is_file() && !m.is_symlink(),
                    "Lien ou dossier inattendu. Aucun fichier ne sera supprimé à cet emplacement."
                );
                Ok(Some(path))
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            directory(self.base.parent().unwrap().parent().unwrap())?,
            "Rebranche le disque de destination."
        );
        if directory(self.base.parent().unwrap())? && directory(&self.base)? {
            for name in &self.files {
                self.check(name)?;
            }
        }
        Ok(())
    }

    pub fn run(self) -> Result<()> {
        self.validate()?;
        if !directory(&self.base)? {
            return Ok(());
        }
        let mut dirs = std::collections::BTreeSet::from([self.base.clone()]);
        for name in &self.files {
            if let Some(path) = self.check(name)? {
                fs::remove_file(&path).context("Impossible de supprimer un fichier local. Vérifie ses permissions et ferme les applications qui l’utilisent.")?;
                dirs.extend(
                    path.ancestors()
                        .skip(1)
                        .take_while(|p| *p != self.base)
                        .map(Path::to_owned),
                );
            }
        }
        for dir in dirs.into_iter().rev() {
            if let Err(e) = fs::remove_dir(dir)
                && !matches!(e.kind(), ErrorKind::NotFound | ErrorKind::DirectoryNotEmpty)
            {
                return Err(e.into());
            }
        }
        Ok(())
    }
}
