mod install;

use super::*;
use anyhow::{Context as _, Result, ensure};
use protocol::CloudReply;
use serde::{Deserialize, Serialize};
use serde_json::json;

// S3 jobs start at one. Use the same isolated HTTPS helper, never its credentials.
pub const REQUEST: u64 = 0;
const DAY: Duration = Duration::from_secs(24 * 3600);

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub automatic: bool,
    pub install_on_quit: bool,
    pub(super) archive: Option<(String, PathBuf)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    digest: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    blocked: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            automatic: true,
            install_on_quit: true,
            archive: None,
            digest: None,
            blocked: None,
        }
    }
}

impl Settings {
    pub fn allow_retry(&mut self) {
        self.blocked = None;
    }
    pub fn clear_archive(&mut self) {
        self.archive = None;
        self.digest = None;
    }
}

fn newer(version: &str, current: &str) -> bool {
    fn parse(s: &str) -> Option<[u32; 3]> {
        let mut parts = s.split('.');
        let mut numbers = [0; 3];
        for n in &mut numbers {
            let part = parts.next()?;
            *n = part.parse().ok()?;
            if part != n.to_string() {
                return None;
            }
        }
        parts.next().is_none().then_some(numbers)
    }
    let (base, dev) = current
        .split_once('-')
        .map_or((current, false), |(v, _)| (v, true));
    matches!((parse(version),parse(base)),(Some(v),Some(local)) if v>local || (dev && v==local))
}

fn valid_digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())
}

#[derive(Default)]
pub struct Updates {
    pub status: String,
    pending: Option<tempfile::TempDir>,
    last_check: Option<Instant>,
}

fn archive_name(version: &str) -> String {
    let platform = if cfg!(windows) {
        "Windows-x64"
    } else {
        "macOS-arm64"
    };
    format!("Rottent-{version}-{platform}.zip")
}

impl Updates {
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub fn disconnect(&mut self) {
        if self.pending.take().is_some() {
            self.last_check = None;
            self.status = "Vérification interrompue.".into();
        }
    }
}

impl Desk {
    pub fn update_archive(&self) -> Option<(&str, &std::path::Path)> {
        self.library
            .updates
            .archive
            .as_ref()
            .filter(|(version, _)| newer(version, env!("CARGO_PKG_VERSION")))
            .map(|(v, p)| (v.as_str(), p.as_path()))
    }

    pub fn pending_install(&self) -> Option<(&str, &std::path::Path, &str)> {
        let settings = &self.library.updates;
        let (version, path) = self.update_archive()?;
        let hash = settings.digest.as_deref()?;
        (settings.install_on_quit
            && settings.blocked.as_deref() != Some(version)
            && valid_digest(hash)
            && path.is_absolute()
            && path.file_name()? == std::ffi::OsStr::new(&archive_name(version)))
        .then_some((version, path, hash))
    }

    pub fn schedule_update(&mut self, now: Instant) {
        if self.library.updates.automatic
            && self.online()
            && !self.updates.busy()
            && self
                .updates
                .last_check
                .is_none_or(|t| now.saturating_duration_since(t) >= DAY)
        {
            self.check_update(now);
        }
    }

    pub fn check_update(&mut self, now: Instant) {
        if self.updates.busy() {
            return;
        }
        self.updates.last_check = Some(now);
        self.updates.status = match self.begin_check() {
            Ok(()) => "Vérification sur GitHub…".into(),
            Err(e) => Failure::message(&e),
        };
    }

    fn begin_check(&mut self) -> Result<()> {
        let engine = self
            .engine
            .as_ref()
            .filter(|e| e.ready)
            .context("Connexion requise pour vérifier les mises à jour.")?;
        let dir = self.folder.restore_dir()?;
        let cached = self
            .update_archive()
            .filter(|(_, path)| {
                path.is_file()
                    && self
                        .library
                        .updates
                        .digest
                        .as_deref()
                        .is_some_and(valid_digest)
            })
            .map(|(v, _)| v);
        let task = json!({
            "action":"update", "current":env!("CARGO_PKG_VERSION"), "cached":cached,
            "output":dir.path().file_name().unwrap().to_string_lossy(),
            "multi":self.folder.multiple_volumes()
        });
        engine
            .commands
            .send(Command::Cloud {
                request: REQUEST,
                task,
            })
            .map_err(|_| anyhow::anyhow!("Session indisponible."))?;
        self.updates.pending = Some(dir);
        Ok(())
    }

    pub fn update_event(&mut self, reply: CloudReply) {
        if !self.updates.busy() {
            return;
        }
        if !reply.finished {
            self.updates.status = format!(
                "Téléchargement · {} sur {}",
                ui::bytes(reply.done),
                ui::bytes(reply.total)
            );
            return;
        }
        let dir = self.updates.pending.take().unwrap();
        if let Some(err) = reply.error {
            self.updates.status = err;
            return;
        }
        let Some(version) = reply.name else {
            self.updates.status = "Tu utilises déjà la dernière version disponible.".into();
            if self.library.updates.archive.is_some() {
                self.library.updates.clear_archive();
                self.save()
            }
            return;
        };
        self.updates.status = match self.finish_update(dir, &version, reply.sha256.as_deref()) {
            Ok(()) => format!("Version {version} téléchargée et vérifiée."),
            Err(e) => Failure::message(&e),
        };
    }

    fn finish_update(
        &mut self,
        dir: tempfile::TempDir,
        version: &str,
        digest: Option<&str>,
    ) -> Result<()> {
        ensure!(
            newer(version, env!("CARGO_PKG_VERSION")),
            "Version GitHub invalide."
        );
        let hash = digest
            .filter(|s| valid_digest(s))
            .context("Empreinte GitHub invalide.")?;
        if !dir.path().join("data").exists() {
            if !self
                .update_archive()
                .is_some_and(|(v, p)| v == version && p.is_file())
                || self.library.updates.digest.as_deref() != Some(hash)
            {
                self.library.updates.clear_archive();
                self.save();
                anyhow::bail!("Archive modifiée ou introuvable. Relance la vérification.");
            }
            return Ok(());
        }
        let path = self.folder.finish_restore(dir, &archive_name(version))?;
        self.library.updates.archive = Some((version.to_owned(), path));
        self.library.updates.digest = Some(hash.into());
        self.save();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CloudReply, Command, DAY, Desk, Duration, Engine, Event, Instant, REQUEST, Root, Store,
        archive_name,
    };
    use gpui::{Modifiers, TestAppContext, prelude::*};
    use std::sync::mpsc;

    #[test]
    fn missing_update_preferences_default_to_automatic_but_saved_choices_win() {
        for json in [r#"{"items":[]}"#, r#"{"items":[],"updates":{}}"#] {
            let library: crate::model::Library = serde_json::from_str(json).unwrap();
            assert!(library.updates.automatic && library.updates.install_on_quit);
        }
        let previous: super::Settings = serde_json::from_str(r#"{"automatic":false}"#).unwrap();
        assert!(!previous.automatic && previous.install_on_quit);
        let manual_install: super::Settings =
            serde_json::from_str(r#"{"install_on_quit":false}"#).unwrap();
        assert!(manual_install.automatic && !manual_install.install_on_quit);
    }

    #[test]
    fn only_a_newer_stable_build_is_eligible() {
        for v in [
            "0.4.5",
            "0.4.6",
            "0.4.7-dev",
            "0.04.7",
            "../7.0.0",
            "0.4.6.1",
        ] {
            assert!(!super::newer(v, "0.4.6"));
        }
        assert!(super::newer("0.4.10", "0.4.6"));
        assert!(super::newer("0.4.6", "0.4.6-dev"));
        let previous: super::Settings =
            serde_json::from_str(r#"{"automatic":true,"archive":["1.2.3","old.zip"]}"#).unwrap();
        assert!(previous.automatic && previous.install_on_quit && previous.digest.is_none());
    }

    #[gpui::test]
    fn rollback_prevents_install_loops(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let (store, mut library) = Store::open(home.path()).unwrap();
        store
            .write_private(
                "update-result.json",
                &serde_json::json!({"version":"1.2.3","status":"restored"}),
            )
            .unwrap();
        let archive = ("1.2.3".to_string(), home.path().join(archive_name("1.2.3")));
        library.updates.digest = Some("ab".repeat(32));
        library.updates.archive = Some(archive.clone());
        cx.update(gpui_component::init);
        cx.add_window_view(|w, cx| {
            let view = cx.new(|cx| {
                let mut d = Desk::new(store, library, w, cx);
                assert!(d.message.as_deref().unwrap().contains("restaurée"));
                assert!(d.update_archive().is_none());
                d.library.updates.archive = Some(archive);
                d.library.updates.digest = Some("ab".repeat(32));
                assert!(d.pending_install().is_none());
                d.library.updates.allow_retry();
                assert!(d.pending_install().is_some());
                d.library.updates.digest = None;
                assert!(d.pending_install().is_none());
                d
            });
            Root::new(view, w, cx)
        });
    }

    #[gpui::test]
    fn updates_download_by_default_and_can_be_disabled(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let (store, library) = Store::open(home.path()).unwrap();
        cx.update(gpui_component::init);
        let mut handle = None;
        let (_, cx) = cx.add_window_view(|w, cx| {
            let view = cx.new(|cx| Desk::new(store, library, w, cx));
            handle = Some(view.clone());
            Root::new(view, w, cx)
        });
        let desk = handle.unwrap();
        cx.run_until_parked();
        cx.update(|_, cx| {
            desk.update(cx, |d, cx| {
                assert!(d.library.updates.automatic);
                assert!(!d.updates.busy());
                d.folder.prepare_session(&d.library).unwrap();
                let (commands, rx) = mpsc::channel();
                let (tx, events) = mpsc::channel();
                d.engine = Some(Engine::mock(commands, events, true));
                let now = Instant::now();
                d.poll_at(now, cx);
                let Command::Cloud { request, task } = rx.try_recv().unwrap() else {
                    panic!()
                };
                assert_eq!(request, REQUEST);
                assert_eq!(task["action"], "update");
                assert!(task.get("config").is_none());
                let file = d
                    .folder
                    .downloads
                    .join(task["output"].as_str().unwrap())
                    .join("data");
                std::fs::write(file, b"zip fixture").unwrap();
                tx.send(Event::Cloud {
                    request,
                    reply: CloudReply {
                        finished: true,
                        name: Some("1.2.3".into()),
                        sha256: Some("ab".repeat(32)),
                        ..Default::default()
                    },
                })
                .unwrap();
                d.poll_at(now, cx);
                let (_, path) = d.update_archive().unwrap();
                assert!(path.ends_with(archive_name("1.2.3")) && path.is_file());
                assert!(d.pending_install().is_some());
                d.library.updates.install_on_quit = false;
                assert!(d.pending_install().is_none());
                d.poll_at(now + Duration::from_secs(60), cx);
                assert!(rx.try_recv().is_err());
                d.poll_at(now + DAY, cx);
                let Command::Cloud { task, .. } = rx.try_recv().unwrap() else {
                    panic!()
                };
                assert_eq!(task["cached"], "1.2.3");
                d.clear_engine();
                assert!(!d.updates.busy());
            })
        });
        for id in ["updates", "auto-update"] {
            let center = cx.debug_bounds(id).unwrap().center();
            cx.simulate_mouse_move(center, None, Modifiers::default());
            cx.simulate_click(center, Modifiers::default());
            cx.run_until_parked();
        }
        cx.update(|_, cx| {
            desk.update(cx, |d, cx| {
                let saved: crate::model::Library = d
                    .folder
                    .read_private("library.json", 8192)
                    .unwrap()
                    .unwrap();
                assert!(!saved.updates.automatic);
                let (commands, rx) = mpsc::channel();
                let (_tx, events) = mpsc::channel();
                d.engine = Some(Engine::mock(commands, events, true));
                d.poll_at(Instant::now() + DAY + DAY, cx);
                assert!(!d.updates.busy() && rx.try_recv().is_err());
            });
        });
    }
}
