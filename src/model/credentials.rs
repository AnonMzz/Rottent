use super::{Library, Store};
use crate::vpn::Profile;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
#[cfg(windows)]
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Read},
};
use zeroize::Zeroizing;

const FILE: &str = "vpn.json";

#[derive(Serialize, Deserialize)]
pub struct Credentials {
    pub profile_sha256: String,
    pub username: String,
    pub password: Zeroizing<String>,
}

impl Credentials {
    pub fn empty(profile: &Profile) -> Self {
        Self {
            profile_sha256: profile.fingerprint.clone(),
            username: String::new(),
            password: Zeroizing::new(String::new()),
        }
    }
}

impl Store {
    fn profile_path(&self) -> std::path::PathBuf {
        self.folder.join("profile.ovpn")
    }

    pub fn load_profile(&self, library: &mut Library) -> Result<Option<Profile>> {
        let Some(path) = library.profile.as_ref() else {
            return Ok(None);
        };
        if library.profile_local {
            return Profile::load(&self.profile_path()).map(Some);
        }
        let profile = Profile::load(path)?;
        // A replaced profile must never silently become the trusted private copy.
        if library.profile_sha256.as_deref() == Some(&profile.fingerprint) {
            self.copy_profile(path, &profile)?;
            library.profile_local = true;
            self.save(library)?;
        }
        Ok(Some(profile))
    }

    pub fn copy_profile(&self, path: &std::path::Path, profile: &Profile) -> Result<()> {
        use sha2::{Digest, Sha256};
        use std::io::Write;
        let bytes = Zeroizing::new(super::read_limited(path, 1024 * 1024)?);
        ensure!(
            format!("{:x}", Sha256::digest(&*bytes)) == profile.fingerprint,
            "Le profil VPN a été modifié pendant l’import."
        );
        let mut tmp = tempfile::NamedTempFile::new_in(&self.folder)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        tmp.persist(self.profile_path())
            .context("Impossible de conserver une copie privée du profil VPN.")?;
        Ok(())
    }

    pub fn forget_profile(&self) -> Result<()> {
        match fs::remove_file(self.profile_path()) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            other => Ok(other?),
        }
    }

    pub fn saved_login(&self, profile: &Profile, fingerprint: Option<&str>) -> Result<Credentials> {
        // Older libraries stored the fingerprint only in vpn.json. A replacement
        // profile must not be able to bypass that check by dropping auth-user-pass.
        ensure!(
            fingerprint.is_none_or(|saved| saved == profile.fingerprint)
                && (profile.auth
                    || fingerprint.is_some()
                    || !self.folder.join(FILE).try_exists()?),
            "Le profil VPN a changé. Vérifie le fichier .ovpn avant de te connecter."
        );
        if !profile.auth {
            return Ok(Credentials::empty(profile));
        }
        self.credentials(profile)
            .context("Impossible de lire vpn.json. Vérifie les identifiants dans le panneau VPN.")?
            .context("Enregistre tes identifiants dans le panneau VPN pour activer la connexion automatique.")
    }

    pub fn credentials(&self, profile: &Profile) -> Result<Option<Credentials>> {
        let Some(record): Option<Credentials> = self.read_private(FILE, 8192)? else {
            return Ok(None);
        };
        if profile.fingerprint != record.profile_sha256 || !profile.auth {
            return Ok(None);
        }
        Profile::validate_login(&record.username, &record.password)?;
        Ok(Some(record))
    }

    pub fn save_credentials(&self, credentials: &Credentials) -> Result<()> {
        Profile::validate_login(&credentials.username, &credentials.password)?;
        self.write_private(FILE, credentials)
    }

    pub(crate) fn read_private<T: serde::de::DeserializeOwned>(
        &self,
        name: &str,
        max: u64,
    ) -> Result<Option<T>> {
        let mut opts = OpenOptions::new();
        #[cfg(unix)]
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        #[cfg(windows)]
        opts.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
        let file = match opts.read(true).open(self.folder.join(name)) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        let meta = file.metadata()?;
        #[cfg(windows)]
        ensure!(
            meta.is_file() && meta.file_attributes() & 0x400 == 0,
            "Fichier {name} non valide."
        );
        #[cfg(unix)]
        ensure!(
            meta.is_file() && meta.nlink() == 1 && meta.mode() & 0o077 == 0,
            "Permissions incorrectes pour {name}."
        );
        let mut bytes = Zeroizing::new(Vec::new());
        file.take(max + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= max, "Fichier {name} trop volumineux.");
        Ok(Some(
            serde_json::from_slice(&bytes).with_context(|| format!("Fichier {name} illisible."))?,
        ))
    }

    pub(crate) fn write_private(&self, name: &str, value: &impl Serialize) -> Result<()> {
        let mut tmp = tempfile::NamedTempFile::new_in(&self.folder)?;
        #[cfg(unix)]
        tmp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
        serde_json::to_writer_pretty(tmp.as_file_mut(), value)?;
        tmp.as_file().sync_all()?;
        tmp.persist(self.folder.join(name))?;
        Ok(())
    }

    pub fn forget_credentials(&self) -> Result<()> {
        self.remove_private(FILE)
    }

    pub(crate) fn remove_private(&self, name: &str) -> Result<()> {
        match fs::remove_file(self.folder.join(name)) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    #[test]
    fn copied_profile_survives_removal_and_rejects_replaced_original() {
        let home = tempfile::tempdir().unwrap();
        let (store, mut lib) = Store::open(home.path()).unwrap();
        let path = home.path().join("demo.ovpn");
        let text = "remote 192.0.2.1\n<ca>\nca\n</ca>\n";
        fs::write(&path, text).unwrap();
        let profile = Profile::load(&path).unwrap();
        lib.profile = Some(path.clone());
        lib.profile_sha256 = Some(profile.fingerprint.clone());
        fs::write(&path, text.replace(".1", ".2")).unwrap();
        assert!(store.copy_profile(&path, &profile).is_err());
        assert!(!store.profile_path().exists());
        fs::write(&path, text).unwrap();
        store.load_profile(&mut lib).unwrap();
        assert!(lib.profile_local);
        #[cfg(unix)]
        assert_eq!(
            store.profile_path().metadata().unwrap().mode() & 0o777,
            0o600
        );
        fs::remove_file(&path).unwrap();
        drop(store);
        let (store, mut lib) = Store::open(home.path()).unwrap();
        assert_eq!(
            store.load_profile(&mut lib).unwrap().unwrap().fingerprint,
            profile.fingerprint
        );
        store.forget_profile().unwrap();
        assert!(!store.profile_path().exists());
    }

    #[test]
    fn certificate_login_only_reuses_the_selected_profile() {
        let home = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(home.path()).unwrap();
        let path = home.path().join("cert.ovpn");
        fs::write(
            &path,
            "remote 192.0.2.1\n<ca>\nca\n</ca>\n<cert>\ncert\n</cert>\n<key>\nkey\n</key>\n",
        )
        .unwrap();
        let profile = Profile::load(&path).unwrap();
        let login = store
            .saved_login(&profile, Some(&profile.fingerprint))
            .unwrap();
        assert!(login.username.is_empty() && login.password.is_empty());
        assert!(store.saved_login(&profile, None).is_ok());
        assert!(store.saved_login(&profile, Some("old")).is_err());
        store
            .save_credentials(&Credentials {
                profile_sha256: "old".into(),
                username: "test".into(),
                password: Zeroizing::new("fixture".into()),
            })
            .unwrap();
        assert!(store.saved_login(&profile, None).is_err());
    }

    #[test]
    #[cfg(unix)]
    fn credentials_are_private_and_bound_to_the_profile() {
        let home = tempfile::tempdir().unwrap();
        let profile = home.path().join("test.ovpn");
        let load = |host: &str| {
            fs::write(
                &profile,
                format!("remote {host}\nauth-user-pass\n<ca>\ntest\n</ca>\n"),
            )
            .unwrap();
            Profile::load(&profile).unwrap()
        };
        let first = load("192.0.2.1");
        let credentials = Credentials {
            profile_sha256: first.fingerprint.clone(),
            username: "test".into(),
            password: Zeroizing::new(" p@ss \"test\" ".into()),
        };
        let (store, _) = Store::open(home.path()).unwrap();
        store.save_credentials(&credentials).unwrap();
        drop(store);
        let (store, _) = Store::open(home.path()).unwrap();
        let path = store.folder.join(FILE);
        assert_eq!(path.metadata().unwrap().mode() & 0o777, 0o600);
        assert_eq!(
            store.credentials(&first).unwrap().unwrap().password,
            credentials.password
        );
        let second = load("192.0.2.3");
        assert!(store.credentials(&second).unwrap().is_none());
        assert!(store.saved_login(&second, None).is_err());
        assert!(
            store
                .saved_login(&second, Some(&first.fingerprint))
                .is_err()
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(store.credentials(&first).is_err());
        assert!(store.saved_login(&first, None).is_err());
        store.forget_credentials().unwrap();
        symlink(&profile, &path).unwrap();
        assert!(store.credentials(&first).is_err());
        store.save_credentials(&credentials).unwrap();
        assert!(!path.is_symlink());
        assert!(fs::read_to_string(&profile).unwrap().starts_with("remote "));
        store.forget_credentials().unwrap();
        assert!(!path.exists());
    }
}
