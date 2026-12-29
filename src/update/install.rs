use super::*;
use std::io::Write;
use std::process::{Command as Process, Stdio};

const REPORT: &str = "update-result.json";

#[derive(Serialize, Deserialize)]
struct Report {
    version: String,
    status: String,
    #[serde(default)]
    backup: Option<PathBuf>,
}

fn helper(exe: &std::path::Path) -> Result<PathBuf> {
    let dir = exe.parent().context("Installation introuvable.")?;
    #[cfg(windows)]
    let path = dir.join("RottentUpdater.exe");
    #[cfg(not(windows))]
    let path = dir.join("../Resources/Session/RottentUpdater");
    Ok(path)
}

fn launch(store: &Store, archive: &std::path::Path, version: &str, digest: &str) -> Result<()> {
    let exe = std::env::current_exe()?;
    let state = store.state_dir();
    let payload = serde_json::to_vec(&json!({
        "pid": std::process::id(), "exe": exe, "archive": archive,
        "version": version, "sha256": digest,
    }))?;
    // The Windows process must run outside the portable folder so its own
    // executable can also be updated. Do not copy anything out of the ZIP.
    let mut source = std::fs::File::open(helper(&exe)?)?;
    let mut copy = tempfile::NamedTempFile::new_in(state)?;
    std::io::copy(&mut source, &mut copy)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        copy.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o700))?;
    }
    copy.as_file().sync_all()?;
    let worker = state.join(if cfg!(windows) {
        "update-agent.exe"
    } else {
        "update-agent"
    });
    drop(copy.persist(&worker)?);
    let mut process = Process::new(worker);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        process.creation_flags(0x08000000);
    }
    let mut child = process
        .current_dir(state)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    child
        .stdin
        .take()
        .context("Installation interrompue.")?
        .write_all(&payload)?;
    // The updater must outlive the GUI, wait for its exit and take the
    // library lock before it is allowed to replace a single file.
    Ok(())
}

impl Desk {
    pub(crate) fn shutdown(&mut self) {
        self.reconnect = None;
        self.engine.take();
        if self.folder.save(&self.library).is_err() {
            return;
        }
        let Some((version, path, digest)) = self.pending_install() else {
            return;
        };
        // Leave an interruption marker even if starting the worker fails.
        let record = Report {
            version: version.into(),
            status: "failed".into(),
            backup: None,
        };
        if self.folder.write_private(REPORT, &record).is_ok() {
            let _ = launch(&self.folder, path, version, digest);
        }
    }

    pub(crate) fn previous_update(&mut self) {
        let Ok(Some(report)) = self.folder.read_private::<Report>(REPORT, 8192) else {
            return;
        };
        let settings = &mut self.library.updates;
        let version = &report.version;
        if settings.archive.as_ref().is_some_and(|(v, _)| v == version) {
            settings.clear_archive();
        }
        let installed = version == env!("CARGO_PKG_VERSION") && report.status != "recovery";
        let message = if installed {
            settings.blocked = None;
            format!("Rottent {version} a été installé.")
        } else {
            // A bad release must not trigger an install / restore loop.
            settings.blocked = Some(version.clone());
            self.updates.last_check = Some(Instant::now());
            match report.status.as_str(){
                "damaged"=>"Archive absente ou modifiée. Ton application est intacte. Relance la vérification.".into(),
                "restored"=>"La mise à jour a échoué. L’ancienne version a été restaurée.".into(),
                "recovery"=>format!("Restauration incomplète. Sauvegarde conservée dans {}",report.backup.unwrap_or_default().display()),
                _=>"Installation impossible. Vérifie l’espace libre et les droits d’écriture du dossier de Rottent.".into(),
            }
        };
        if !installed && self.message.is_none() {
            self.message = Some(message.clone())
        }
        self.updates.status = message;
        if self.folder.save(&self.library).is_ok() {
            let _ = self.folder.remove_private(REPORT);
        }
    }
}
