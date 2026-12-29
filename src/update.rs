use super::*;
use anyhow::{Context as _, Result, ensure};
use protocol::CloudReply;
use serde::{Deserialize, Serialize};
use serde_json::json;

// S3 jobs start at one. Use the same isolated HTTPS helper, never its credentials.
pub const REQUEST: u64 = 0;
const DAY: Duration = Duration::from_secs(24 * 3600);

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub automatic: bool,
    pub(super) archive: Option<(String, PathBuf)>,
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
            .filter(|(version, _)| version != env!("CARGO_PKG_VERSION"))
            .map(|(v, p)| (v.as_str(), p.as_path()))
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
            .context("Connecte le VPN pour vérifier les mises à jour.")?;
        let dir = self.folder.restore_dir()?;
        let cached = self
            .update_archive()
            .filter(|(_, path)| path.is_file())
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
            if self.library.updates.archive.take().is_some() {
                self.save()
            }
            return;
        };
        self.updates.status = match self.finish_update(dir, &version) {
            Ok(()) => format!("Version {version} prête à installer."),
            Err(e) => Failure::message(&e),
        };
    }

    fn finish_update(&mut self, dir: tempfile::TempDir, version: &str) -> Result<()> {
        ensure!(
            version.split('.').count() == 3
                && version
                    .split('.')
                    .all(|s| s.parse::<u32>().is_ok_and(|n| n.to_string() == s)),
            "Version GitHub invalide."
        );
        if !dir.path().join("data").exists() {
            ensure!(
                self.update_archive()
                    .is_some_and(|(v, p)| v == version && p.is_file()),
                "Archive introuvable. Relance la vérification."
            );
            return Ok(());
        }
        let path = self.folder.finish_restore(dir, &archive_name(version))?;
        self.library.updates.archive = Some((version.to_owned(), path));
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

    #[gpui::test]
    fn checks_use_the_tunnel_once_and_leave_a_verified_zip_for_the_user(cx: &mut TestAppContext) {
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
        for id in ["updates", "auto-update"] {
            let center = cx.debug_bounds(id).unwrap().center();
            cx.simulate_mouse_move(center, None, Modifiers::default());
            cx.simulate_click(center, Modifiers::default());
            cx.run_until_parked();
        }
        cx.update(|_, cx| {
            desk.update(cx, |d, cx| {
                assert!(d.library.updates.automatic);
                assert!(!d.updates.busy());
                d.folder.prepare_session(&d.library).unwrap();
                let (commands, rx) = mpsc::channel();
                let (tx, events) = mpsc::channel();
                d.engine = Some(Engine {
                    commands,
                    events,
                    ready: true,
                });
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
                        ..Default::default()
                    },
                })
                .unwrap();
                d.poll_at(now, cx);
                let (_, path) = d.update_archive().unwrap();
                assert!(path.ends_with(archive_name("1.2.3")) && path.is_file());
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
    }
}
