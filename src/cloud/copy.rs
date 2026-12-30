use super::*;
use tempfile::TempDir;

// One GET at a time, keeping the whole transfer private until the last
// object is closed. Dropping the operation also discards partial files.
pub(super) struct LocalCopy {
    id: String,
    prefix: String,
    encrypted: bool,
    files: Vec<String>,
    index: usize,
    received: u64,
}

impl LocalCopy {
    fn next(self, dir: TempDir) -> Operation {
        let key = if self.encrypted {
            format!("{}{:08}.rottent-aes", self.prefix, self.index + 1)
        } else {
            format!("{}{}", self.prefix, self.files[self.index])
        };
        Operation::Get {
            key,
            dir,
            copy: Some(self),
        }
    }
}

impl Operation {
    fn local_copy(&self) -> Option<&LocalCopy> {
        match self {
            Self::Get { copy, .. } => copy.as_ref(),
            _ => None,
        }
    }

    pub(super) fn status(&self, fallback: &str) -> String {
        match self.local_copy() {
            Some(copy) if copy.files.len() > 1 => {
                format!(
                    "Copie sur le disque · Fichier {}/{}",
                    copy.index + 1,
                    copy.files.len()
                )
            }
            Some(_) => "Copie sur le disque".into(),
            None => fallback.into(),
        }
    }
}

impl Drive {
    pub(super) fn local_copy(&self) -> Option<&LocalCopy> {
        self.pending.as_ref().and_then(|(_, op)| op.local_copy())
    }

    pub fn copying(&self, id: &str) -> bool {
        self.local_copy().is_some_and(|c| c.id == id)
    }
}

impl Desk {
    // A single-object export can also complete its card. Never turn a
    // request for one document into a download of an entire collection.
    pub(super) fn single_file_transfer(&self, object: usize) -> Option<usize> {
        let key = &self.drive.objects.get(object)?.key;
        let config = self.drive.config.as_ref()?;
        self.library.items.iter().position(|item| {
            let Some(t) = &item.cloud else { return false };
            if !item.finished
                || t.local
                || t.bucket != config.bucket
                || t.endpoint != config.endpoint
                || t.completed > 1
            {
                return false;
            }
            let Some(relative) = key.strip_prefix(&t.prefix) else {
                return false;
            };
            let [file] = item.files.as_slice() else {
                return false;
            };
            Store::valid_copy_path(file)
                && if t.encrypted {
                    relative == "00000001.rottent-aes"
                } else {
                    file == relative
                }
        })
    }

    pub(super) fn copy_to_disk(&mut self, i: usize) -> Result<()> {
        let item = self
            .library
            .items
            .get(i)
            .context("Transfert indisponible.")?;
        let config = self.original_bucket(i)?;
        let target = item.cloud.as_ref().unwrap();
        ensure!(
            item.finished && !target.local,
            "Ce transfert n’est pas terminé ou possède déjà une copie locale."
        );
        ensure!(
            !target.encrypted || !config.password.trim().is_empty(),
            "Renseigne la clé AES du bucket pour déchiffrer ces fichiers."
        );
        let mut files = item.transfer_files()?;
        ensure!(
            files.iter().all(|file| Store::valid_copy_path(file)),
            "Chemin S3 incompatible avec le disque. Ouvre le nuage pour copier les fichiers individuellement."
        );
        if files.is_empty() && target.encrypted {
            // Old magnets may only have numbered keys. The authenticated AES
            // header supplies each original path when the object arrives.
            ensure!(
                target.completed <= 1_000_000,
                "Nombre de fichiers S3 invalide."
            );
            files.resize(target.completed, String::new());
        }
        ensure!(
            !files.is_empty() && (target.completed == 0 || target.completed == files.len()),
            "Liste des fichiers incomplète. Ouvre le nuage pour les copier individuellement."
        );
        let copy = LocalCopy {
            id: item.id.clone(),
            prefix: target.prefix.clone(),
            encrypted: target.encrypted,
            files,
            index: 0,
            received: 0,
        };
        self.manage(copy.next(self.folder.restore_dir()?))
    }

    pub(super) fn receive_copy(
        &mut self,
        mut copy: LocalCopy,
        dir: TempDir,
        name: Option<String>,
    ) -> Result<()> {
        let file = &mut copy.files[copy.index];
        if copy.encrypted {
            let name = name.context("Nom du fichier chiffré indisponible.")?;
            ensure!(
                file.is_empty() || *file == name,
                "Le fichier S3 ne correspond pas au transfert."
            );
            *file = name;
        }
        copy.received = copy
            .received
            .saturating_add(self.folder.stage_copy_file(&dir, file)?);
        copy.index += 1;
        if copy.index < copy.files.len() {
            return self.manage(copy.next(dir));
        }
        // Other items may have been inserted or removed during the copy.
        let i = self
            .library
            .items
            .iter()
            .position(|item| {
                item.id == copy.id && item.cloud.as_ref().is_some_and(|t| t.prefix == copy.prefix)
            })
            .context("Transfert indisponible.")?;
        let item = &self.library.items[i];
        // S3 upload totals exclude torrent padding and AES overhead.
        ensure!(
            item.total == 0 || item.total == copy.received,
            "La taille des fichiers S3 ne correspond plus au transfert. Vérifie le bucket."
        );
        let path = self
            .folder
            .finish_copy(&mut self.library, i, &dir, copy.files)?;
        self.drive.status = format!("Enregistré dans {}", path.display());
        Ok(())
    }
}

#[cfg(test)]
mod tests;
