// libVLC 3.x. All calls that can wait for I/O, including stop, run off the UI
// thread. The two players do not share either a file position or an audio track.
use super::*;
use libloading::Library;
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    ptr,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

type Ptr = *mut c_void;
#[repr(C)]
struct Description {
    id: c_int,
    name: *const c_char,
    next: *mut Description,
}

type Open = unsafe extern "C" fn(Ptr, *mut Ptr, *mut u64) -> c_int;
type Read = unsafe extern "C" fn(Ptr, *mut u8, usize) -> isize;
type Seek = unsafe extern "C" fn(Ptr, u64) -> c_int;
type Close = unsafe extern "C" fn(Ptr);
type Setup =
    unsafe extern "C" fn(*mut Ptr, *mut c_char, *mut u32, *mut u32, *mut u32, *mut u32) -> u32;
type Lock = unsafe extern "C" fn(Ptr, *mut Ptr) -> Ptr;
type Unlock = unsafe extern "C" fn(Ptr, Ptr, *const Ptr);

macro_rules! bindings{
    ($($name:ident:fn($($arg:ty),*) $(-> $ret:ty)?),* $(,)?)=>{
        struct Api{
            $($name:unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
            _lib:Library,_core:Library,
        }
        impl Api{
            fn load()->Result<Self>{
                let root=super::runtime()?;
                #[cfg(target_os="macos")]
                let (root,core,lib)=(root.join("lib"),"libvlccore.dylib","libvlc.dylib");
                #[cfg(windows)]
                let (core,lib)=("libvlccore.dll","libvlc.dll");
                // Load the bundled core before libvlc resolves its @rpath / DLL dependency.
                unsafe {
                    let core=Library::new(root.join(core))?;
                    let lib=Library::new(root.join(lib))?;
                    Ok(Self{$($name:*lib.get(concat!("libvlc_",stringify!($name),"\0").as_bytes())?,)*
                        _lib:lib,_core:core})
                }
            }
        }
    }
}
bindings! {
    new:fn(c_int,*const *const c_char)->Ptr,
    release:fn(Ptr),
    media_new_callbacks:fn(Ptr,Open,Read,Seek,Close,Ptr)->Ptr,
    media_add_option:fn(Ptr,*const c_char),
    media_release:fn(Ptr),
    media_player_new_from_media:fn(Ptr)->Ptr,
    media_player_release:fn(Ptr),
    media_player_play:fn(Ptr)->c_int,
    media_player_stop:fn(Ptr),
    media_player_set_pause:fn(Ptr,c_int),
    media_player_get_state:fn(Ptr)->c_int,
    media_player_get_length:fn(Ptr)->i64,
    media_player_get_time:fn(Ptr)->i64,
    media_player_set_time:fn(Ptr,i64),
    media_player_set_rate:fn(Ptr,f32)->c_int,
    audio_get_track_description:fn(Ptr)->*mut Description,
    audio_get_track:fn(Ptr)->c_int,
    audio_set_track:fn(Ptr,c_int)->c_int,
    video_get_spu_description:fn(Ptr)->*mut Description,
    video_get_spu:fn(Ptr)->c_int,
    video_set_spu:fn(Ptr,c_int)->c_int,
    track_description_list_release:fn(*mut Description),
    audio_set_volume:fn(Ptr,c_int)->c_int,
    video_set_callbacks:fn(Ptr,Lock,Unlock,Option<unsafe extern "C" fn(Ptr,Ptr)>,Ptr),
    video_set_format_callbacks:fn(Ptr,Setup,Close),
}

struct Input {
    source: SharedSource,
    size: u64,
    preview: Option<Arc<AtomicBool>>,
    hardware: Mutex<Option<&'static str>>,
    frames: Arc<Mutex<Option<Picture>>>,
}
struct Cursor {
    preview: Option<Arc<AtomicBool>>,
    source: SharedSource,
    pos: u64,
    size: u64,
}
// SAFETY: libVLC pairs each successful open with close and serializes
// read/seek on that cursor. Input lives until the player has stopped.
unsafe extern "C" fn open(input: Ptr, out: *mut Ptr, size: *mut u64) -> c_int {
    unsafe {
        let i = &*input.cast::<Input>();
        *size = i.size;
        *out = Box::into_raw(Box::new(Cursor {
            source: i.source.clone(),
            preview: i.preview.clone(),
            pos: 0,
            size: i.size,
        }))
        .cast();
    }
    0
}
unsafe extern "C" fn close(p: Ptr) {
    unsafe { drop(Box::from_raw(p.cast::<Cursor>())) }
}
unsafe extern "C" fn read(p: Ptr, dst: *mut u8, len: usize) -> isize {
    if len == 0 {
        return 0;
    }
    let cursor = unsafe { &mut *p.cast::<Cursor>() };
    let dst = unsafe { std::slice::from_raw_parts_mut(dst, len.min(BLOCK as usize)) };
    let Ok(mut source) = cursor.source.lock() else {
        return -1;
    };
    let cache_only = cursor
        .preview
        .as_ref()
        .is_some_and(|flag| flag.load(Ordering::Relaxed));
    match source.read(cursor.pos, dst, cache_only) {
        Ok(n) => {
            cursor.pos += n as u64;
            n as isize
        }
        Err(_) => -1,
    }
}
unsafe extern "C" fn seek(p: Ptr, pos: u64) -> c_int {
    let cursor = unsafe { &mut *p.cast::<Cursor>() };
    if pos > cursor.size {
        return -1;
    }
    cursor.pos = pos;
    0
}

struct Surface {
    width: u32,
    height: u32,
    bytes: usize,
    frames: Arc<Mutex<Option<Picture>>>,
}
// These are the decoder's actual fourcc codes supplied by libVLC, before
// the conversion to our memory output. Never infer acceleration from a suffix.
fn hardware(chroma: &[u8]) -> Option<&'static str> {
    match chroma {
        b"CVPN" | b"CVPY" | b"CVPI" | b"CVPB" | b"CVPP" => Some("VideoToolbox"),
        b"DX11" | b"DX10" => Some("D3D11VA"),
        b"DXA9" | b"DXA0" => Some("DXVA2"),
        _ => None,
    }
}

// libVLC 3 blends subtitles on the decoder surface when the requested
// output is no larger than the source. VideoToolbox and Direct3D surfaces
// are opaque, so request one extra pair of lines to blend *after* the
// conversion to writable BGRA. Keep allocations bounded, even on bad input.
fn output_size(chroma: &[u8], width: u32, height: u32, preview: bool) -> (u32, u32) {
    let opaque = hardware(chroma).is_some();
    if !preview && opaque && width.max(height) <= 4096 && width.min(height) <= 2304 {
        return (width.next_multiple_of(8), height + 2);
    }
    let (max_w, max_h) = if preview {
        (256., 144.)
    } else {
        (1920., 1080.)
    };
    let scale = (max_w / width as f64).min(max_h / height as f64).min(1.);
    let w = ((width as f64 * scale).round() as u32)
        .max(1)
        .next_multiple_of(8);
    let h = ((height as f64 * scale).round() as u32).max(1);
    // With 4:2:0 surfaces VLC can leave an incomplete chroma row at the
    // bottom of an odd-height thumbnail. Scale to whole chroma samples.
    let h = if preview { h.max(2) & !1 } else { h };
    (w, h)
}

#[test]
fn opaque_surfaces_blend_after_conversion_and_previews_stay_small() {
    for format in [b"CVPN", b"CVPP", b"DX11", b"DX10", b"DXA9", b"DXA0"] {
        let (w, h) = output_size(format, 3840, 2160, false);
        assert!(w * h > 3840 * 2160 && w % 8 == 0);
        assert_eq!(output_size(format, 3840, 2160, true), (256, 144));
        assert_eq!(output_size(format, 7680, 4320, false), (1920, 1080));
    }
    // 1920 × 804 videos can have a padded 816-line decode surface.
    // 256 × 109 left a green strip in the last rows on VideoToolbox.
    for chroma in [b"CVPN", b"DX11", b"I420"] {
        assert_eq!(output_size(chroma, 1920, 816, true), (256, 108));
        assert_eq!(output_size(chroma, 1920, 804, true), (256, 106));
    }
    assert_eq!(hardware(b"CVPP"), Some("VideoToolbox"));
    assert_eq!(hardware(b"DX11"), Some("D3D11VA"));
    assert_eq!(hardware(b"DXA9"), Some("DXVA2"));
    assert_eq!(hardware(b"I420"), None);
    assert_eq!(output_size(b"I420", 1280, 720, false), (1280, 720));
}

// SAFETY: setup replaces libVLC's opaque pointer for this video output only.
// Request one packed BGRA plane. Pitch and line count are 32-aligned.
unsafe extern "C" fn setup(
    opaque: *mut Ptr,
    chroma: *mut c_char,
    w: *mut u32,
    h: *mut u32,
    pitch: *mut u32,
    lines: *mut u32,
) -> u32 {
    unsafe {
        let input = &*(*opaque).cast::<Input>();
        if *w == 0 || *h == 0 {
            return 0;
        }
        let original = std::slice::from_raw_parts(chroma.cast::<u8>(), 4);
        #[cfg(test)]
        eprintln!(
            "VLC surface {:?} {} x {} preview={}",
            String::from_utf8_lossy(original),
            *w,
            *h,
            input.preview.is_some()
        );
        if let Ok(mut mode) = input.hardware.lock() {
            *mode = hardware(original);
        }
        (*w, *h) = output_size(original, *w, *h, input.preview.is_some());
        *pitch = *w * 4;
        *lines = (*h).next_multiple_of(32);
        ptr::copy_nonoverlapping(b"BGRA".as_ptr(), chroma.cast(), 4);
        *opaque = Box::into_raw(Box::new(Surface {
            width: *w,
            height: *h,
            bytes: (*pitch * *lines) as usize,
            frames: input.frames.clone(),
        }))
        .cast();
    }
    1
}
unsafe extern "C" fn cleanup(surface: Ptr) {
    unsafe { drop(Box::from_raw(surface.cast::<Surface>())) }
}
// The picture token holds the original allocation. Only the aligned part
// is handed to the decoder and read back after it signals unlock.
unsafe extern "C" fn lock(surface: Ptr, planes: *mut Ptr) -> Ptr {
    unsafe {
        let fmt = &*surface.cast::<Surface>();
        let mut bytes = Box::new(vec![0u8; fmt.bytes + 31]);
        let raw = bytes.as_mut_ptr();
        *planes = raw.add(raw.align_offset(32)).cast();
        Box::into_raw(bytes).cast()
    }
}
unsafe extern "C" fn unlock(surface: Ptr, picture: Ptr, _planes: *const Ptr) {
    let fmt = unsafe { &*surface.cast::<Surface>() };
    let mut bytes = unsafe { *Box::from_raw(picture.cast::<Vec<u8>>()) };
    let offset = bytes.as_ptr().align_offset(32);
    let len = (fmt.width * fmt.height * 4) as usize;
    bytes.copy_within(offset..offset + len, 0);
    bytes.truncate(len);
    if let Some(pixels) = image::RgbaImage::from_raw(fmt.width, fmt.height, bytes)
        && let Ok(mut frame) = fmt.frames.lock()
    {
        *frame = Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])));
    }
}

fn track_label(name: &str, index: usize) -> String {
    let label = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let label = label.trim();
    if label.is_empty() {
        return format!("Piste {index}");
    }
    if let Some((title, lang)) = label.strip_suffix(']').and_then(|v| v.rsplit_once(" - [")) {
        let language = match lang {
            "English" => "Anglais",
            "French" => "Français",
            "German" => "Allemand",
            "Spanish" => "Espagnol",
            "Japanese" => "Japonais",
            "Italian" => "Italien",
            "Korean" => "Coréen",
            "Portuguese" => "Portugais",
            "Chinese" => "Chinois",
            "Russian" => "Russe",
            "Arabic" => "Arabe",
            "Dutch" => "Néerlandais",
            other => other,
        };
        if title.eq_ignore_ascii_case(lang) || title.eq_ignore_ascii_case(language) {
            return language.into();
        }
        return format!("{language} · {title}");
    }
    label.to_string()
}

struct Decoder {
    api: &'static Api,
    instance: Ptr,
    player: Ptr,
    input: Box<Input>,
}
impl Decoder {
    fn start(
        source: SharedSource,
        size: u64,
        format: &str,
        preview: Option<Arc<AtomicBool>>,
    ) -> Result<Self> {
        static API: OnceLock<Option<Api>> = OnceLock::new();
        let api = API
            .get_or_init(|| Api::load().ok())
            .as_ref()
            .context("libVLC")?;
        let mut input = Box::new(Input {
            source,
            size,
            preview,
            hardware: Mutex::default(),
            frames: Arc::default(),
        });
        let opaque = ptr::from_mut(&mut *input).cast();
        let mut args = vec![
            c"--quiet",
            c"--no-video-title-show",
            c"--no-sub-autodetect-file",
            c"--no-metadata-network-access",
            c"--ignore-config",
            c"--no-media-library",
            c"--no-stats",
            c"--file-caching=450",
            // VLC raises the buffer (KiB) to fit a single read (bytes).
            c"--prefetch-read-size=65536",
            c"--prefetch-buffer-size=512",
            c"--prefetch-seek-threshold=65536",
        ];
        if input.preview.is_some() {
            args.extend([c"--no-audio", c"--no-spu", c"--no-sout-all"])
        }
        // Let VLC probe the codec, profile and driver, including D3D11VA /
        // DXVA2 on Windows. Do not pin a decoder: unsupported streams can
        // still be opened by a software module.
        args.push(c"--avcodec-hw=any");
        #[cfg(target_os = "macos")]
        args.extend([c"--videotoolbox", c"--videotoolbox-hw-decoder-only"]);
        // Pin the demuxer rather than interpreting a mislabeled object as a
        // network playlist. No object name or credential goes to the decoder.
        let demux = match format {
            "MKV" | "WEBM" | "MK3D" => "mkv",
            "MP4" | "MOV" | "M4V" | "F4V" | "QT" | "3GP" | "3G2" => {
                // VLC's mp4 demuxer can signal EOF prematurely on a ranged seek.
                args.push(c"--avformat-format=mov");
                "avformat"
            }
            "AVI" | "DIVX" => "avi",
            "TS" | "MTS" | "M2TS" => "ts",
            "WMV" | "ASF" => "asf",
            "OGV" | "OGM" => "ogg",
            _ => "avformat",
        };
        let args: Vec<_> = args.iter().map(|s| s.as_ptr()).collect();
        let demux = CString::new(format!(":demux={demux}"))?;
        unsafe {
            let instance = (api.new)(args.len() as i32, args.as_ptr());
            ensure!(!instance.is_null());
            let media = (api.media_new_callbacks)(instance, open, read, seek, close, opaque);
            if media.is_null() {
                (api.release)(instance);
                anyhow::bail!("media")
            }
            (api.media_add_option)(media, demux.as_ptr());
            let player = (api.media_player_new_from_media)(media);
            (api.media_release)(media);
            if player.is_null() {
                (api.release)(instance);
                anyhow::bail!("player")
            }
            let decoder = Self {
                api,
                instance,
                player,
                input,
            };
            (api.video_set_callbacks)(player, lock, unlock, None, opaque);
            (api.video_set_format_callbacks)(player, setup, cleanup);
            ensure!((api.media_player_play)(player) == 0);
            Ok(decoder)
        }
    }
    fn state(&self) -> i32 {
        unsafe { (self.api.media_player_get_state)(self.player) }
    }
    fn time(&self) -> i64 {
        unsafe { (self.api.media_player_get_time)(self.player) }
    }
    fn duration(&self) -> i64 {
        unsafe { (self.api.media_player_get_length)(self.player) }
    }
    fn pause(&self, pause: bool) {
        unsafe { (self.api.media_player_set_pause)(self.player, i32::from(pause)) }
    }
    fn seek(&self, pos: i64) {
        unsafe { (self.api.media_player_set_time)(self.player, pos) }
    }
    fn frame(&self) -> Option<Picture> {
        self.input.frames.lock().unwrap().take()
    }
    fn tracks(&self, kind: TrackKind) -> TrackList {
        let mut choices = Vec::new();
        // libVLC owns this linked list. Copy the labels and IDs before releasing
        // it. IDs need not be consecutive and are not list positions.
        let current = unsafe {
            let (head, current) = match kind {
                TrackKind::Audio => (
                    (self.api.audio_get_track_description)(self.player),
                    (self.api.audio_get_track)(self.player),
                ),
                TrackKind::Subtitles => (
                    (self.api.video_get_spu_description)(self.player),
                    (self.api.video_get_spu)(self.player),
                ),
            };
            let mut item = head;
            while let Some(d) = item.as_ref() {
                if d.id >= 0 {
                    let label = if d.name.is_null() {
                        String::new()
                    } else {
                        CStr::from_ptr(d.name).to_string_lossy().into_owned()
                    };
                    choices.push((d.id, track_label(&label, choices.len() + 1)));
                }
                item = d.next;
            }
            if !head.is_null() {
                (self.api.track_description_list_release)(head)
            }
            current
        };
        if kind == TrackKind::Subtitles && !choices.is_empty() {
            choices.insert(0, (-1, "Désactivés".into()));
        }
        let current = choices
            .iter()
            .any(|(id, _)| *id == current)
            .then_some(current);
        TrackList { choices, current }
    }
    fn select(&self, kind: TrackKind, id: i32) -> bool {
        unsafe {
            match kind {
                TrackKind::Audio => (self.api.audio_set_track)(self.player, id) == 0,
                TrackKind::Subtitles => (self.api.video_set_spu)(self.player, id) == 0,
            }
        }
    }
    fn volume(&self, v: i32) {
        unsafe {
            (self.api.audio_set_volume)(self.player, v);
        }
    }
}
impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe {
            (self.api.media_player_stop)(self.player);
            (self.api.media_player_release)(self.player);
            (self.api.release)(self.instance);
        }
    }
}

type SharedSource = Arc<Mutex<dyn Source>>;
type SharedOutput = Arc<Mutex<Output>>;
pub(super) fn play(
    source: SharedSource,
    size: u64,
    format: String,
    rx: Receiver<Control>,
    out: &SharedOutput,
    wanted: Arc<Mutex<Option<Preview>>>,
) -> Result<()> {
    let mut video = Decoder::start(source.clone(), size, &format, None)?;
    let (end, exit) = mpsc::channel::<()>();
    let (art, stream, kind) = (out.clone(), source.clone(), format.clone());
    thread::spawn(move || previews(stream, size, kind, art, wanted, exit));
    let mut last = Instant::now() - Duration::from_secs(1);
    let mut rate = 0;
    let mut volume = 85;
    let mut set_volume = true;
    let mut refresh_tracks = Instant::now();
    let mut selected_audio = None;
    let mut selected_subtitle = None;
    let mut restore_tracks = false;
    loop {
        match rx.recv_timeout(Duration::from_millis(8)) {
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Ok(control) => {
                if video.state() == 6 && matches!(control, Control::Pause | Control::Seek(_)) {
                    video = Decoder::start(source.clone(), size, &format, None)?;
                    set_volume = true;
                    restore_tracks = true;
                } else if matches!(control, Control::Pause) {
                    video.pause(video.state() != 4)
                }
                match control {
                    Control::Select(kind, id) => {
                        if video.select(kind, id) {
                            match kind {
                                TrackKind::Audio => selected_audio = Some(id),
                                TrackKind::Subtitles => {
                                    selected_subtitle = Some(id);
                                    // Replay the active cue even when it started before selection.
                                    if id >= 0 {
                                        video.seek(video.time().max(0));
                                    }
                                }
                            }
                        } else {
                            out.lock().unwrap().track_failed = true;
                        }
                        refresh_tracks = Instant::now();
                    }
                    Control::Volume(v) => {
                        volume = v;
                        video.volume(v)
                    }
                    Control::Seek(pos) => video.seek(pos),
                    Control::Rate => {
                        rate = (rate + 1) % SPEEDS.len();
                        unsafe {
                            (video.api.media_player_set_rate)(video.player, SPEEDS[rate]);
                        }
                    }
                    _ => (),
                }
                last = Instant::now() - Duration::from_secs(1);
            }
        }
        if let Some(frame) = video.frame() {
            out.lock().unwrap().frame = Some(frame)
        }
        if last.elapsed() >= Duration::from_millis(120) {
            last = Instant::now();
            let state = video.state();
            if state == 3 && set_volume {
                video.volume(volume);
                set_volume = false;
            }
            if matches!(state, 3 | 4) && (restore_tracks || Instant::now() >= refresh_tracks) {
                if restore_tracks {
                    if let Some(id) = selected_audio {
                        video.select(TrackKind::Audio, id);
                    }
                    if let Some(id) = selected_subtitle {
                        video.select(TrackKind::Subtitles, id);
                    }
                    restore_tracks = false;
                }
                let tracks = Tracks {
                    audio: video.tracks(TrackKind::Audio),
                    subtitles: video.tracks(TrackKind::Subtitles),
                };
                out.lock().unwrap().tracks = Some(tracks);
                refresh_tracks = Instant::now() + Duration::from_millis(650);
            }
            let status = Status {
                hardware: *video.input.hardware.lock().unwrap(),
                time: video.time(),
                duration: video.duration(),
                paused: state == 4,
                ended: state == 6,
                error: state == 7,
            };
            out.lock().unwrap().status = Some(status);
        }
    }
    drop(end);
    Ok(())
}

// Keep a single silent decoder. An explicit hover can interrupt an automatic
// seek, but the latter can never trigger a new S3 download.
fn previews(
    source: SharedSource,
    size: u64,
    format: String,
    out: SharedOutput,
    wanted: Arc<Mutex<Option<Preview>>>,
    exit: Receiver<()>,
) {
    let mut decoder: Option<Decoder> = None;
    let cache_only = Arc::new(AtomicBool::new(true));
    let mut target = None;
    let mut since = Instant::now();
    loop {
        if !matches!(
            exit.recv_timeout(Duration::from_millis(20)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            break;
        }
        let next = *wanted.lock().unwrap();
        if target != next {
            target = next;
            since = Instant::now();
        }
        let Some(task) = target else {
            if since.elapsed() > Duration::from_secs(30) {
                decoder = None
            }
            continue;
        };
        if !task.cache_only && since.elapsed() < Duration::from_millis(75) {
            continue;
        }
        cache_only.store(task.cache_only, Ordering::Relaxed);
        if decoder.as_ref().is_none_or(|d| d.state() >= 6) {
            let Ok(d) = Decoder::start(source.clone(), size, &format, Some(cache_only.clone()))
            else {
                return;
            };
            decoder = Some(d);
        }
        let d = decoder.as_ref().unwrap();
        let mut picture = None;
        let mut seek = None;
        let timeout = Duration::from_secs(if task.cache_only { 2 } else { 5 });
        while since.elapsed() < timeout {
            if exit
                .try_recv()
                .is_err_and(|e| e == mpsc::TryRecvError::Disconnected)
            {
                return;
            }
            if *wanted.lock().unwrap() != target || d.state() >= 6 {
                break;
            }
            if let Some(start) = seek {
                if let Some(frame) = d.frame()
                    && (d.time() - task.ms).abs() < 1000
                    && Instant::now().duration_since(start) > Duration::from_millis(50)
                {
                    picture = Some(frame);
                    break;
                }
            } else if d.duration() > 0 {
                d.frame();
                d.seek(task.ms);
                d.pause(false);
                seek = Some(Instant::now());
            }
            thread::sleep(Duration::from_millis(15));
        }
        cache_only.store(true, Ordering::Relaxed);
        d.pause(true);
        let mut request = wanted.lock().unwrap();
        if *request == target {
            let failed = picture.is_none();
            out.lock().unwrap().preview = Some((task, picture));
            *request = None;
            target = None;
            since = Instant::now();
            drop(request);
            if failed {
                // Stopping libVLC can wait on I/O. Never hold a UI lock here.
                decoder = None;
            }
        }
    }
}
