use super::*;
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub concurrent: u32,
    pub s3_concurrent: u32,
    pub download: u32,
    pub upload: u32,
    pub no_upload: bool,
}

impl Settings {
    pub fn slots(self) -> usize {
        if self.concurrent == 0 {
            usize::MAX
        } else {
            self.concurrent as usize
        }
    }

    pub fn cloud_slots(self) -> usize {
        // Auto follows an explicit total. With both fields blank keep S3 serial.
        match self.s3_concurrent {
            0 => self.concurrent.max(1) as usize,
            n => self.slots().min(n as usize),
        }
    }

    pub fn has_rates(self) -> bool {
        self.download != 0 || self.upload != 0 || self.no_upload
    }
}

pub struct Form {
    pub concurrent: Entity<InputState>,
    pub s3_concurrent: Entity<InputState>,
    pub download: Entity<InputState>,
    pub upload: Entity<InputState>,
    pub no_upload: bool,
}

impl Form {
    pub fn new(s: Settings, window: &mut Window, cx: &mut Context<Desk>) -> Self {
        let mut field = |value: u32, placeholder: &'static str| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(if value == 0 {
                        String::new()
                    } else {
                        value.to_string()
                    })
            })
        };
        Self {
            concurrent: field(s.concurrent, "Auto"),
            s3_concurrent: field(s.s3_concurrent, "Auto"),
            download: field(s.download, "Illimité"),
            upload: field(s.upload, "Illimité"),
            no_upload: s.no_upload,
        }
    }

    fn values(&self, cx: &App, previous: Settings) -> Result<Settings> {
        let number = |input: &Entity<InputState>, min: u32, max: u32, label: &str| -> Result<u32> {
            let value = input.read(cx).value();
            let raw = value.trim();
            if raw.is_empty() || raw == "0" {
                return Ok(0);
            }
            let n = raw
                .parse::<u32>()
                .context("Utilise un nombre entier ou laisse le champ vide.")?;
            ensure!(
                (min..=max).contains(&n),
                "{label} doit être compris entre {min} et {max}."
            );
            Ok(n)
        };
        let concurrent = number(&self.concurrent, 1, 99, "Le nombre de transferts")?;
        let s3_concurrent = number(&self.s3_concurrent, 1, 99, "Le nombre de transferts S3")?;
        ensure!(
            concurrent == 0 || s3_concurrent <= concurrent,
            "La limite S3 dépasse le total. Augmente le total ou laisse-le vide."
        );
        Ok(Settings {
            concurrent,
            s3_concurrent,
            download: number(
                &self.download,
                64,
                u32::MAX / 1024,
                "Le débit de réception en Kio/s",
            )?,
            upload: if self.no_upload {
                previous.upload
            } else {
                number(
                    &self.upload,
                    16,
                    u32::MAX / 1024,
                    "Le débit d’envoi en Kio/s",
                )?
            },
            no_upload: self.no_upload,
        })
    }
}

impl Desk {
    pub fn send_limits(&self) {
        let limits = self.library.limits;
        if let Some(engine) = self.engine.as_ref().filter(|e| e.ready) {
            let _ = engine.commands.send(Command::Limits {
                download: limits.download.saturating_mul(1024),
                upload: limits.upload.saturating_mul(1024),
                no_upload: limits.no_upload,
            });
        }
    }

    pub fn apply_limits(&mut self, cx: &App) -> Result<()> {
        let previous = self.library.limits;
        let next = self
            .transfer_form
            .as_ref()
            .context("Réglages fermés.")?
            .values(cx, previous)?;
        if previous == next {
            return Ok(());
        }
        self.library.limits = next;
        if let Err(e) = self.folder.save(&self.library) {
            self.library.limits = previous;
            return Err(e);
        }
        let mut active = 0;
        let mut uploads = 0;
        for i in (0..self.library.items.len()).rev() {
            let item = &mut self.library.items[i];
            let cloud = item.cloud.is_some();
            if !item.card.running && !self.drive.uploading(&item.id) {
                continue;
            }
            let restart =
                cfg!(target_os = "macos") && !cloud && previous.no_upload != next.no_upload;
            if restart || active >= next.slots() || (cloud && uploads >= next.cloud_slots()) {
                let id = item.id.clone();
                item.idle();
                self.stop_transfer(id, cloud);
            } else {
                active += 1;
                uploads += usize::from(cloud);
            }
        }
        self.send_limits();
        self.pump_transfers();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{Act, Command, Desk, Engine, Event, Item, Panel, Root, Store, cloud, protocol};
    use gpui::{AppContext, TestAppContext};
    use std::sync::mpsc;

    #[test]
    fn auto_cloud_follows_total_or_starts_with_one() {
        let mut settings: super::Settings = serde_json::from_str(r#"{"download":256}"#).unwrap();
        assert_eq!(settings.cloud_slots(), 1);
        assert_eq!(settings.slots(), usize::MAX);
        settings.s3_concurrent = 99;
        assert_eq!(settings.cloud_slots(), 99);
        settings.concurrent = 5;
        assert_eq!(settings.cloud_slots(), 5);
        settings.s3_concurrent = 0;
        assert_eq!(settings.cloud_slots(), 5);
    }

    #[gpui::test]
    fn cloud_limits_change_live_and_leave_room_for_local_jobs(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let (store, library) = Store::open(home.path()).unwrap();
        cx.update(gpui_component::init);
        cx.add_window_view(|w, cx| {
            let view = cx.new(|cx| {
                let mut d = Desk::new(store, library, w, cx);
                let (commands, rx) = mpsc::channel();
                let (_tx, events) = mpsc::channel();
                d.engine = Some(Engine { commands, events, ready: true });
                d.drive.config = Some(serde_json::from_value(serde_json::json!({
                    "endpoint":"https://s3.example.test","bucket":"fixture","region":"auto",
                    "access":"fixture","secret":"fixture","password":"","encrypt":false
                })).unwrap());
                let item = |n: usize| Item::from_magnet(&format!("magnet:?xt=urn:btih:{n:040x}")).unwrap();
                d.awaiting.extend((1..=6).map(item));
                d.place(cloud::Placement::Cloud);
                let pop = || {
                    let Command::Cloud { request, .. } = rx.try_recv().unwrap() else { panic!() };
                    request
                };
                pop();
                assert!(rx.try_recv().is_err());
                let mut set = |d: &mut Desk, value: &'static str| {
                    d.act(Act::Show(Panel::Transfers), w, cx);
                    let f = d.transfer_form.as_ref().unwrap();
                    f.concurrent.update(cx, |s, cx| s.set_value("5", w, cx));
                    f.s3_concurrent.update(cx, |s, cx| s.set_value(value, w, cx));
                    d.act(Act::ApplyLimits, w, cx);
                };
                set(&mut d, "6");
                assert!(d.message.take().unwrap().contains("S3"));
                assert_eq!(d.library.limits.s3_concurrent, 0);
                assert!(rx.try_recv().is_err());
                set(&mut d, "4");
                assert!(matches!(rx.try_recv(), Ok(Command::Limits {..})));
                pop();
                pop();
                let fourth = pop();
                assert!(rx.try_recv().is_err());
                d.awaiting.extend((7..=8).map(item));
                d.place(cloud::Placement::Local);
                assert!(matches!(rx.try_recv(), Ok(Command::Start {id,..}) if id == format!("{:040x}",7)));
                assert!(rx.try_recv().is_err());
                set(&mut d, "3");
                assert!(matches!(rx.try_recv(), Ok(Command::CancelCloud {request}) if request == fourth));
                assert!(matches!(rx.try_recv(), Ok(Command::Limits {..})));
                assert!(rx.try_recv().is_err());
                d.cloud_event(fourth, protocol::CloudReply {finished:true, ..Default::default()});
                assert!(matches!(rx.try_recv(), Ok(Command::Start {id,..}) if id == format!("{:040x}",8)));
                assert!(rx.try_recv().is_err());
                let saved: crate::Library = d.folder.read_private("library.json",1<<20).unwrap().unwrap();
                assert_eq!(saved.limits.s3_concurrent, 3);
                d
            });
            Root::new(view,w,cx)
        });
    }

    #[gpui::test]
    fn settings_apply_before_start_and_pending_jobs_fill_free_slots(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let (store, library) = Store::open(home.path()).unwrap();
        cx.update(gpui_component::init);
        cx.add_window_view(|w, cx| {
            let view = cx.new(|cx| {
                let mut d = Desk::new(store, library, w, cx);
                let (commands, rx) = mpsc::channel();
                let (tx, events) = mpsc::channel();
                d.engine = Some(Engine { commands, events, ready: false });
                let add = |d: &mut Desk, n: usize| {
                    let item = Item::from_magnet(&format!("magnet:?xt=urn:btih:{n:040x}")).unwrap();
                    d.insert(item).unwrap();
                };
                for i in 1..=4 { add(&mut d, i); }
                d.act(Act::Show(Panel::Transfers), w, cx);
                let f = d.transfer_form.as_ref().unwrap();
                f.concurrent.update(cx, |s, cx| s.set_value("2", w, cx));
                f.download.update(cx, |s, cx| s.set_value("512", w, cx));
                d.act(Act::PeerUpload, w, cx);
                d.act(Act::ApplyLimits, w, cx);
                assert!(d.message.is_none());
                assert!(rx.try_recv().is_err());
                tx.send(Event::Ready).unwrap();
                d.poll(cx);
                assert!(matches!(rx.try_recv(), Ok(Command::Limits {download:524288, no_upload:true,..})));
                let start = |n: usize| {
                    assert!(matches!(rx.try_recv(), Ok(Command::Start {id,..}) if id == format!("{n:040x}")));
                };
                start(1);
                start(2);
                assert!(rx.try_recv().is_err());
                d.act(Act::Toggle(3), w, cx);
                assert!(matches!(rx.try_recv(), Ok(Command::Stop {..})));
                start(3);
                tx.send(Event::Progress(protocol::Progress {id: format!("{:040x}",2), finished:true, ..Default::default()})).unwrap();
                d.poll(cx);
                start(4);
                d.act(Act::Show(Panel::Transfers),w,cx);
                d.transfer_form.as_ref().unwrap().concurrent.update(cx, |s,cx|s.set_value("1",w,cx));
                d.act(Act::ApplyLimits,w,cx);
                assert!(matches!(rx.try_recv(),Ok(Command::Stop{id}) if id==format!("{:040x}",4)));
                assert!(matches!(rx.try_recv(),Ok(Command::Limits{ .. })));
                assert!(rx.try_recv().is_err());
                assert!(d.library.items[0].active() && !d.library.items[0].card.running);
                assert_eq!(d.library.limits.concurrent, 1);
                d.act(Act::Remove(1),w,cx);
                d.act(Act::ConfirmRemoval,w,cx);
                assert!(matches!(rx.try_recv(), Ok(Command::Stop {..})));
                start(4);
                d
            });
            Root::new(view,w,cx)
        });
    }

    #[gpui::test]
    fn two_cloud_jobs_have_separate_slots_and_receipts(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let (store, mut library) = Store::open(home.path()).unwrap();
        library.limits.concurrent = 2;
        cx.update(gpui_component::init);
        cx.add_window_view(|w, cx| {
            let view = cx.new(|cx| {
                let mut d = Desk::new(store, library, w, cx);
                let (commands, rx) = mpsc::channel();
                let (_tx, events) = mpsc::channel();
                d.engine = Some(Engine {
                    commands,
                    events,
                    ready: true,
                });
                d.drive.config = Some(
                    serde_json::from_value(serde_json::json!({
                        "endpoint":"https://s3.example.test","bucket":"fixture","region":"auto",
                        "access":"fixture","secret":"fixture","password":"","encrypt":false
                    }))
                    .unwrap(),
                );
                for i in 1..=3 {
                    d.awaiting
                        .push(Item::from_magnet(&format!("magnet:?xt=urn:btih:{i:040x}")).unwrap());
                }
                d.place(cloud::Placement::Cloud);
                let take = || {
                    let Command::Cloud { request, task } = rx.try_recv().unwrap() else {
                        panic!("expected cloud job")
                    };
                    assert_eq!(task["action"], "put");
                    request
                };
                let (first, second) = (take(), take());
                assert!(rx.try_recv().is_err());
                d.cloud_event(
                    second,
                    protocol::CloudReply {
                        finished: true,
                        ..Default::default()
                    },
                );
                let third = take();
                assert!(first != second && second != third);
                assert!(d.library.items[1].finished);
                d.cloud_event(
                    first,
                    protocol::CloudReply {
                        done: 9,
                        total: 10,
                        ..Default::default()
                    },
                );
                assert_eq!(d.library.items[2].done, 9);
                assert_eq!(d.library.items[0].done, 0);
                assert!(rx.try_recv().is_err());
                d
            });
            Root::new(view, w, cx)
        });
    }
}
