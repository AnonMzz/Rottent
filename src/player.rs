mod previews;
mod vlc;
use crate::protocol::{CloudReply, Command};
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use gpui::{App, RenderImage};
use previews::{Preview, Thumbnails};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

pub fn runtime() -> Result<std::path::PathBuf> {
    let exe = std::env::current_exe()?;
    let dir = exe.parent().context("runtime")?;
    #[cfg(target_os = "macos")]
    let path = dir.join("../Resources/VideoLAN");
    #[cfg(windows)]
    let path = dir.join("VideoLAN");
    #[cfg(all(debug_assertions, target_os = "macos"))]
    if !path.is_dir() {
        return Ok("/Applications/VLC.app/Contents/MacOS".into());
    }
    Ok(path)
}

const BLOCK: u64 = 1 << 20;
const INTRO: u64 = 256 << 10;

// The header and first frames can arrive before the full first MiB.
fn block_range(pos: u64, size: u64) -> (u64, u64) {
    if pos < INTRO {
        (0, INTRO.min(size))
    } else if pos < BLOCK {
        (INTRO, BLOCK.min(size))
    } else {
        let start = pos / BLOCK * BLOCK;
        (start, start.saturating_add(BLOCK).min(size))
    }
}
type Picture = Arc<RenderImage>;

pub(crate) trait Source: Send {
    fn read(&mut self, pos: u64, dst: &mut [u8], cache_only: bool) -> Result<usize>;
}

impl Source for std::fs::File {
    fn read(&mut self, pos: u64, dst: &mut [u8], _cache_only: bool) -> Result<usize> {
        use std::io::{Read, Seek, SeekFrom};
        self.seek(SeekFrom::Start(pos))?;
        Ok(Read::read(self, dst)?)
    }
}

// Both decoder cursors share a bounded cache and a single authenticated read
// at a time. Dropping the player immediately interrupts any waiting decoder.
pub(crate) struct CloudSource {
    request: u64,
    commands: Sender<Command>,
    replies: Receiver<CloudReply>,
    cache: VecDeque<(u64, Zeroizing<Vec<u8>>)>,
    size: u64,
}
#[cfg(target_os = "macos")]
impl CloudSource {
    pub(crate) fn for_tv(
        request: u64,
        commands: Sender<Command>,
        replies: Receiver<CloudReply>,
        size: u64,
    ) -> Self {
        Self {
            request,
            commands,
            replies,
            cache: VecDeque::new(),
            size,
        }
    }
}
impl Source for CloudSource {
    fn read(&mut self, pos: u64, dst: &mut [u8], cache_only: bool) -> Result<usize> {
        if pos >= self.size || dst.is_empty() {
            return Ok(0);
        }
        let (start, end) = block_range(pos, self.size);
        if let Some(i) = self.cache.iter().position(|(p, _)| *p == start) {
            self.cache.swap(0, i);
        } else {
            self.commands
                .send(Command::VideoRead {
                    request: self.request,
                    offset: start,
                    cache_only,
                })
                .ok()
                .context("session")?;
            let reply = self.replies.recv_timeout(Duration::from_secs(40))?;
            ensure!(reply.offset == start);
            let video = reply.video.context("block")?;
            if cache_only && video.is_empty() {
                return Ok(0);
            }
            let block = BASE64_STANDARD.decode(video)?;
            ensure!(block.len() as u64 == end - start);
            if self.cache.len() == 8 {
                self.cache.pop_back();
            }
            self.cache.push_front((start, Zeroizing::new(block)));
        }
        let bytes = &self.cache[0].1[(pos - start) as usize..];
        let n = bytes.len().min(dst.len());
        dst[..n].copy_from_slice(&bytes[..n]);
        Ok(n)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Slider {
    Time,
    Volume,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    Audio,
    Subtitles,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct TrackList {
    pub choices: Vec<(i32, String)>,
    pub current: Option<i32>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tracks {
    pub audio: TrackList,
    pub subtitles: TrackList,
}

#[derive(Clone, Copy)]
pub enum Control {
    Pause,
    Skip(i64),
    Seek(i64),
    Volume(i32),
    Mute,
    Rate,
    Fullscreen,
    Tracks,
    Select(TrackKind, i32),
}
#[derive(Default)]
struct Status {
    hardware: Option<&'static str>,
    time: i64,
    duration: i64,
    paused: bool,
    ended: bool,
    error: bool,
}

#[derive(Default)]
struct Output {
    frame: Option<Picture>,
    preview: Option<(Preview, Option<Picture>)>,
    status: Option<Status>,
    tracks: Option<Tracks>,
    track_failed: bool,
}

pub struct Player {
    remote: Option<(u64, Sender<Command>)>,
    blocks: Option<SyncSender<CloudReply>>,
    controls: Option<Sender<Control>>,
    wanted: Arc<Mutex<Option<Preview>>>,
    output: Arc<Mutex<Output>>,
    pub frame: Option<Picture>,
    pub title: String,
    pub format: String,
    pub hardware: Option<&'static str>,
    pub position: i64,
    pub duration: i64,
    pub preloaded: Option<u8>,
    pub preload_limited: bool,
    pub paused: bool,
    pub ended: bool,
    pub volume: i32,
    restore_volume: i32,
    pub rate: usize,
    pub hover: Option<(f32, i64)>,
    pub dragging: Option<Slider>,
    thumbnails: Thumbnails,
    pub last_input: Instant,
    pub error: bool,
    pub tracks: Tracks,
    pub tracks_open: bool,
    pub track_failed: bool,
    pub initial_fullscreen: bool,
    visible: bool,
}
pub const SPEEDS: [f32; 6] = [1., 1.25, 1.5, 2., 0.5, 0.75];
impl Player {
    pub fn new(
        remote: Option<(u64, Sender<Command>)>,
        title: String,
        format: String,
        fullscreen: bool,
    ) -> Self {
        Self {
            remote,
            title,
            format,
            hardware: None,
            blocks: None,
            controls: None,
            wanted: Arc::default(),
            output: Arc::default(),
            frame: None,
            position: 0,
            duration: 0,
            preloaded: None,
            preload_limited: false,
            paused: false,
            ended: false,
            volume: 85,
            restore_volume: 85,
            rate: 0,
            hover: None,
            dragging: None,
            thumbnails: Thumbnails::default(),
            last_input: Instant::now(),
            error: false,
            tracks: Tracks::default(),
            tracks_open: false,
            track_failed: false,
            initial_fullscreen: fullscreen,
            visible: true,
        }
    }
    pub fn request(&self) -> Option<u64> {
        self.remote.as_ref().map(|(id, _)| *id)
    }
    pub fn local(path: &std::path::Path, fullscreen: bool) -> Result<Self> {
        let name = path
            .file_name()
            .context("Nom de fichier manquant.")?
            .to_string_lossy();
        let clip = crate::cinema::Clip::from_name(&name).context("Vidéo non reconnue.")?;
        let file = std::fs::File::open(path).context("Impossible d’ouvrir la vidéo.")?;
        let size = file.metadata()?.len();
        ensure!(size > 0, "Vidéo vide.");
        let mut player = Self::new(None, clip.local_title(), clip.format, fullscreen);
        player.decode(file, size);
        Ok(player)
    }
    pub fn event(&mut self, reply: CloudReply) -> Result<()> {
        // Progress can arrive while a block is queued or playback is paused.
        // Only actual block replies belong in the decoder's one-slot channel.
        if let Some(percent) = reply.preloaded {
            self.preloaded = Some(percent.min(100));
            self.preload_limited = reply.preload_limited;
            if self.blocks.is_some() && reply.video.is_none() {
                return Ok(());
            }
        }
        if let Some(tx) = &self.blocks {
            return tx
                .try_send(reply)
                .ok()
                .context("La lecture a été interrompue.");
        }
        let size = reply.total;
        ensure!(size > 0, "Vidéo vide.");
        let (tx, replies) = mpsc::sync_channel(1);
        let (request, commands) = self.remote.clone().context("Session vidéo fermée.")?;
        self.blocks = Some(tx);
        self.decode(
            CloudSource {
                request,
                commands,
                replies,
                cache: VecDeque::new(),
                size,
            },
            size,
        );
        Ok(())
    }
    fn decode(&mut self, source: impl Source + 'static, size: u64) {
        let source = Arc::new(Mutex::new(source));
        let (commands, rx) = mpsc::channel();
        self.controls = Some(commands);
        let output = self.output.clone();
        let wanted = self.wanted.clone();
        let format = self.format.clone();
        thread::spawn(move || {
            if vlc::play(source, size, format, rx, &output, wanted).is_err() {
                output.lock().unwrap().status = Some(Status {
                    error: true,
                    ..Default::default()
                });
            }
        });
    }
    pub fn act(&mut self, action: Control) {
        self.last_input = Instant::now();
        let command = match action {
            Control::Tracks => {
                self.tracks_open = !self.tracks_open;
                self.track_failed = false;
                self.move_cursor(None);
                return;
            }
            Control::Select(_, _) => {
                self.tracks_open = false;
                self.track_failed = false;
                action
            }
            Control::Mute => Control::Volume(if self.volume > 0 {
                0
            } else {
                self.restore_volume
            }),
            Control::Skip(by) => Control::Seek(self.position + by),
            a => a,
        };
        let command = match command {
            Control::Seek(ms) => {
                self.move_cursor(None);
                self.position = ms.clamp(0, self.duration);
                Control::Seek(self.position)
            }
            Control::Volume(v) => {
                self.volume = v.clamp(0, 100);
                if self.volume > 0 {
                    self.restore_volume = self.volume
                }
                Control::Volume(self.volume)
            }
            Control::Rate => {
                self.rate = (self.rate + 1) % SPEEDS.len();
                command
            }
            _ => command,
        };
        if let Some(tx) = &self.controls {
            let _ = tx.send(command);
        }
    }
    pub fn move_cursor(&mut self, hover: Option<(f32, i64)>) {
        self.last_input = Instant::now();
        self.hover = hover;
        let mut wanted = self.wanted.lock().unwrap();
        if let Some((_, ms)) = hover
            && !self.thumbnails.contains(ms)
        {
            *wanted = Some(Preview::hover(ms));
        } else if wanted.is_some_and(|task| !task.cache_only) {
            *wanted = None;
        }
    }
    pub fn thumbnail(&self, ms: i64) -> Option<Picture> {
        self.thumbnails.closest(ms, self.duration)
    }
    pub fn show_controls(&self) -> bool {
        self.paused
            || self.ended
            || self.error
            || self.frame.is_none()
            || self.tracks_open
            || self.hover.is_some()
            || self.last_input.elapsed() < Duration::from_secs(3)
    }
    pub fn poll(&mut self, cx: &mut App) -> bool {
        let out = std::mem::take(&mut *self.output.lock().unwrap());
        let mut changed = false;
        if let Some(tracks) = out.tracks {
            changed = self.tracks != tracks;
            self.tracks = tracks;
        }
        if out.track_failed {
            self.track_failed = true;
            self.tracks_open = true;
            changed = true
        }
        if let Some(frame) = out.frame {
            if let Some(old) = self.frame.replace(frame) {
                cx.drop_image(old, None)
            }
            changed = true;
        }
        let available = self
            .preloaded
            .unwrap_or(if self.remote.is_none() { 100 } else { 0 });
        if let Some((task, image)) = out.preview {
            self.thumbnails.finish(task, image, available, cx);
            changed |= self.hover.is_some();
        }
        if let Some(s) = out.status {
            self.hardware = s.hardware;
            self.position = s.time.max(0);
            self.duration = s.duration.max(0);
            self.paused = s.paused;
            self.ended = s.ended;
            self.error = s.error;
            changed = true;
        }
        if self.frame.is_some() && !self.error {
            let mut wanted = self.wanted.lock().unwrap();
            if wanted.is_none() {
                *wanted = self.thumbnails.schedule(
                    self.duration,
                    available,
                    self.hover.map(|(_, ms)| ms),
                );
            }
        }
        let visible = self.show_controls();
        changed |= visible != self.visible;
        self.visible = visible;
        changed
    }
    pub fn clear_images(&mut self, cx: &mut App) {
        if let Some(image) = self.frame.take() {
            cx.drop_image(image, None)
        }
        self.thumbnails.clear(cx);
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.blocks.take();
        self.controls.take();
        if let Some((request, commands)) = self.remote.take() {
            let _ = commands.send(Command::CancelCloud { request });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn timeline_never_toggles_playback(cx: &mut gpui::TestAppContext) {
        use crate::{Desk, Store};
        use gpui::{AppContext, Modifiers, MouseButton, point, px};
        let home = tempfile::tempdir().unwrap();
        let (store, library) = Store::open(home.path()).unwrap();
        let (controls, commands) = mpsc::channel();
        cx.update(gpui_component::init);
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                let mut desk = Desk::new(store, library, window, cx);
                let mut player = Player::new(
                    Some((7, mpsc::channel().0)),
                    "Test".into(),
                    "MKV".into(),
                    false,
                );
                player.preloaded = Some(42);
                player.controls = Some(controls);
                player.duration = 60_000;
                desk.drive.player = Some(player);
                desk
            });
            gpui_component::Root::new(view, window, cx)
        });
        cx.run_until_parked();
        let bar = cx.debug_bounds("timeline").unwrap();
        let preload = cx.debug_bounds("video-preload").unwrap();
        assert!(preload.size.width > px(90.) && preload.right() <= bar.right());
        assert!(preload.bottom() < bar.top());
        let middle = bar.center();
        let mods = Modifiers::default();
        cx.simulate_mouse_move(middle, None, mods);
        cx.simulate_click(middle, mods);
        cx.run_until_parked();
        assert!(
            matches!(commands.try_recv(), Ok(Control::Seek(29999..=30001))),
            "click should only seek"
        );
        assert!(
            commands.try_recv().is_err(),
            "click propagated to the video"
        );
        let end = middle + point(bar.size.width / 4., px(-40.));
        cx.simulate_mouse_down(middle, MouseButton::Left, mods);
        cx.simulate_mouse_move(end, MouseButton::Left, mods);
        cx.simulate_mouse_up(end, MouseButton::Left, mods);
        cx.run_until_parked();
        assert!(matches!(
            commands.try_recv(),
            Ok(Control::Seek(44999..=45001))
        ));
        assert!(commands.try_recv().is_err(), "drag propagated to the video");
        cx.simulate_click(middle - point(px(0.), px(170.)), mods);
        cx.run_until_parked();
        assert!(matches!(commands.try_recv(), Ok(Control::Pause)));
    }

    #[test]
    fn preload_updates_leave_queued_video_blocks_alone() {
        let (commands, _) = mpsc::channel();
        let mut p = Player::new(Some((7, commands)), "Test".into(), "MKV".into(), false);
        let (tx, blocks) = mpsc::sync_channel(1);
        p.blocks = Some(tx);
        p.event(CloudReply {
            video: Some("example".into()),
            ..Default::default()
        })
        .unwrap();
        for percent in [0, 29, 100] {
            let reply = serde_json::from_value(serde_json::json!({"preloaded": percent})).unwrap();
            p.event(reply).unwrap();
            assert_eq!(p.preloaded, Some(percent));
        }
        assert_eq!(blocks.try_recv().unwrap().video.as_deref(), Some("example"));
        assert!(blocks.try_recv().is_err());
    }

    #[test]
    fn independent_cursors_share_ranges() {
        let (commands, requests) = mpsc::channel();
        let (tx, replies) = mpsc::channel();
        let mut source = CloudSource {
            request: 2,
            commands,
            replies,
            cache: VecDeque::new(),
            size: 3 * BLOCK + 3,
        };
        tx.send(CloudReply {
            offset: 3 * BLOCK,
            video: Some(BASE64_STANDARD.encode([9, 8, 7])),
            ..Default::default()
        })
        .unwrap();
        let mut buf = [0; 2];
        assert_eq!(source.read(3 * BLOCK + 1, &mut buf, false).unwrap(), 2);
        assert_eq!(buf, [8, 7]);
        assert!(
            matches!(requests.try_recv(),Ok(Command::VideoRead{request:2,offset, cache_only:false}) if offset==3*BLOCK)
        );
        assert_eq!(source.read(3 * BLOCK, &mut buf, false).unwrap(), 2);
        assert_eq!(buf, [9, 8]);
        assert_eq!(source.read(3 * BLOCK + 3, &mut buf, false).unwrap(), 0);
        assert!(requests.try_recv().is_err());
    }

    #[test]
    #[ignore = "requires the VLC runtime and silent demo.mp4 / demo.mkv fixtures"]
    fn play_and_preview() {
        for format in ["MP4", "MKV"] {
            run_clip(
                format,
                &format!("target/native/demo.{}", format.to_lowercase()),
                false,
            )
        }
    }

    #[test]
    #[ignore = "run tests/player.sh for the multilingual MKV fixture"]
    fn switch_tracks() {
        run_clip("MKV", "target/native/tracks/multi.mkv", true);
        if std::env::var_os("ROTTENT_TEST_CODECS").is_some() {
            for codec in ["hevc", "vp9"] {
                eprintln!("Testing {codec}");
                run_clip("MKV", &format!("target/native/tracks/{codec}.mkv"), true);
            }
        }
    }

    // tests/player.sh reserves a black strip at the bottom of the test video.
    // Count bright pixels there to test the rendered output, not only the track ID.
    fn has_subtitle(s: &Output) -> bool {
        s.frame
            .as_ref()
            .and_then(|frame| frame.as_bytes(0))
            .is_some_and(|pixels| {
                pixels
                    .rchunks_exact(4)
                    .take(pixels.len() / 4 / 6)
                    .filter(|pixel| pixel[..3].iter().all(|c| *c > 190))
                    .nth(100)
                    .is_some()
            })
    }

    fn run_clip(format: &'static str, path: &str, multi: bool) {
        let data = std::fs::read(path).unwrap();
        let start = Instant::now();
        let read = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let bytes = read.clone();
        let size = data.len() as u64;
        let (commands, requests) = mpsc::channel();
        let (blocks, replies) = mpsc::sync_channel(1);
        let source = Arc::new(Mutex::new(CloudSource {
            request: 1,
            commands,
            replies,
            cache: VecDeque::new(),
            size,
        }));
        let service = thread::spawn(move || {
            while let Ok(Command::VideoRead { offset, .. }) = requests.recv() {
                let block = &data[offset as usize..block_range(offset, size).1 as usize];
                bytes.fetch_add(block.len(), std::sync::atomic::Ordering::Relaxed);
                blocks
                    .send(CloudReply {
                        offset,
                        video: Some(BASE64_STANDARD.encode(block)),
                        ..Default::default()
                    })
                    .unwrap();
            }
        });
        let (controls, rx) = mpsc::channel();
        let output = Arc::new(Mutex::new(Output::default()));
        let wanted = Arc::new(Mutex::new(None));
        let (out, hover) = (output.clone(), wanted.clone());
        let decoder =
            thread::spawn(move || vlc::play(source, size, format.into(), rx, &out, hover));
        let wait = |check: fn(&Output) -> bool| {
            let start = Instant::now();
            while !check(&output.lock().unwrap()) {
                if decoder.is_finished() || start.elapsed() > Duration::from_secs(12) {
                    return false;
                }
                thread::sleep(Duration::from_millis(40))
            }
            true
        };
        let playing = wait(|s| {
            s.frame.is_some()
                && s.status
                    .as_ref()
                    .is_some_and(|s| s.time > 0 && s.duration > 20000)
        });
        if !playing {
            drop(controls);
            panic!("{format} failed to play: {:?}", decoder.join())
        }
        let received = read.load(std::sync::atomic::Ordering::Relaxed);
        eprintln!(
            "{format} playing after {:?}, {received} of {size} bytes requested",
            start.elapsed()
        );
        if multi {
            assert!(
                received <= 6 * BLOCK as usize,
                "excessive prefetch: {received}"
            );
            assert!(wait(|s| s.tracks.as_ref().is_some_and(|t| t
                .audio
                .choices
                .len()
                == 2
                && t.subtitles.choices.len() == 3)));
            let (second, fr, en) = {
                let snapshot = output.lock().unwrap();
                let t = snapshot.tracks.as_ref().unwrap();
                eprintln!("{t:?}");
                assert_eq!(t.audio.current, Some(t.audio.choices[0].0));
                assert_eq!(t.subtitles.choices[0].0, -1);
                (
                    t.audio.choices[1].0,
                    t.subtitles.choices[1].0,
                    t.subtitles.choices[2].0,
                )
            };
            controls
                .send(Control::Select(TrackKind::Audio, second))
                .unwrap();
            assert!(wait(|s| s
                .tracks
                .as_ref()
                .is_some_and(|t| t.audio.current == Some(t.audio.choices[1].0))));
            assert!(!has_subtitle(&output.lock().unwrap()));
            controls
                .send(Control::Select(TrackKind::Subtitles, fr))
                .unwrap();
            assert!(wait(|s| s
                .tracks
                .as_ref()
                .is_some_and(
                    |t| t.subtitles.current == Some(t.subtitles.choices[1].0)
                )));
            assert!(wait(has_subtitle), "French subtitles were not rendered");
            controls
                .send(Control::Select(TrackKind::Subtitles, en))
                .unwrap();
            assert!(wait(|s| s
                .tracks
                .as_ref()
                .is_some_and(
                    |t| t.subtitles.current == Some(t.subtitles.choices[2].0)
                )));
            controls
                .send(Control::Select(TrackKind::Subtitles, -1))
                .unwrap();
            assert!(wait(|s| s
                .tracks
                .as_ref()
                .is_some_and(|t| t.subtitles.current == Some(-1))));
            assert!(
                wait(|s| !has_subtitle(s)),
                "subtitles still visible after disabling"
            );
            assert!(!output.lock().unwrap().track_failed);
        }
        controls.send(Control::Pause).unwrap();
        assert!(wait(|s| s.status.as_ref().unwrap().paused));
        // The silent decoder can fill the overview without a mouse event.
        // Do this on a distant frame to exercise the seek as well as startup.
        *wanted.lock().unwrap() = Some(Preview {
            ms: 12_000,
            cache_only: true,
        });
        assert!(
            wait(|s| s
                .preview
                .as_ref()
                .is_some_and(|(task, image)| task.cache_only
                    && task.ms == 12_000
                    && image.is_some())),
            "background thumbnail missing"
        );
        assert!(output.lock().unwrap().status.as_ref().unwrap().paused);
        *wanted.lock().unwrap() = Some(Preview::hover(17000));
        assert!(wait(|s| s
            .preview
            .as_ref()
            .is_some_and(|(t, image)| t.ms == 17000 && image.is_some())));
        assert!(output.lock().unwrap().status.as_ref().unwrap().time < 13000);
        if multi {
            // The test clips have a black lower border. Check the actual
            // pixels from libVLC, including the last two thumbnail rows.
            let snapshot = output.lock().unwrap();
            let (_, preview) = snapshot.preview.as_ref().unwrap();
            let pixels = preview.as_ref().unwrap().as_bytes(0).unwrap();
            assert!(
                pixels
                    .rchunks_exact(4)
                    .take(2 * 256)
                    .all(|bgra| bgra[1] < 48),
                "green strip at the bottom of the preview"
            );
        }
        eprintln!("{format} preview at 17s");
        *wanted.lock().unwrap() = Some(Preview::hover(4000));
        assert!(wait(|s| s
            .preview
            .as_ref()
            .is_some_and(|(t, image)| t.ms == 4000 && image.is_some())));
        assert!(output.lock().unwrap().status.as_ref().unwrap().paused);
        controls.send(Control::Seek(8000)).unwrap();
        assert!(wait(|s| s
            .status
            .as_ref()
            .is_some_and(|st| st.paused && (7500..8500).contains(&st.time))));
        controls.send(Control::Pause).unwrap();
        assert!(wait(|s| s.status.as_ref().is_some_and(|st| !st.paused)));
        controls.send(Control::Seek(14000)).unwrap();
        assert!(wait(|s| s
            .status
            .as_ref()
            .is_some_and(|st| !st.paused && st.time >= 14800)));
        drop(controls);
        decoder.join().unwrap().unwrap();
        service.join().unwrap();
        eprintln!("{format} seek and shutdown");
    }
}
