use super::*;
use crate::player::{Control as C, SPEEDS, Slider, TrackKind, TrackList};

fn time(ms: i64) -> String {
    let secs = ms.max(0) / 1000;
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

fn control(
    cx: &Context<Desk>,
    glyph: &'static str,
    tip: &'static str,
    command: C,
) -> Stateful<Div> {
    button(cx, glyph, Act::Video(command))
        .size(px(38.))
        .rounded_full()
        .hover(|s| s.bg(rgba(0xffffff29)))
        .child(icon(glyph, 22., WHITE))
        .tooltip(move |w, cx| Tooltip::new(tip).build(w, cx))
}

const MARGIN: f32 = 32.;
fn progress(x: f32, width: f32) -> f32 {
    ((x - MARGIN) / (width - 2. * MARGIN)).clamp(0., 1.)
}
fn preview(x: f32, width: f32, duration: i64) -> i64 {
    let ms = (progress(x, width) * duration as f32) as i64;
    (ms / 1000 * 1000).min((duration - 500).max(0))
}

fn volume_at(x: f32, width: f32) -> i32 {
    let start = width - MARGIN - (38. + 11.) * 2. - 59. - 11. - 90.;
    ((x - start) / 90. * 100.).round().clamp(0., 100.) as i32
}
impl Desk {
    pub(super) fn video_view(&self, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.drive.player.as_ref().unwrap();
        let size = window.viewport_size();
        let width = f32::from(size.width);
        let height = f32::from(size.height);
        let timeline = height - 90.;
        let fraction = match (p.dragging, p.hover) {
            (Some(Slider::Time), Some((x, _))) => progress(x, width),
            _ => (p.position as f32 / p.duration.max(1) as f32).clamp(0., 1.),
        };
        let mut frame = col()
            .relative()
            .track_focus(&self.focus)
            .size_full()
            .overflow_hidden()
            .bg(rgb(0x08070f))
            .text_color(rgb(WHITE))
            .on_action(cx.listener(|d, _: &Cancel, w, cx| {
                let menu = d.drive.player.as_ref().is_some_and(|p| p.tracks_open);
                d.act(
                    if menu {
                        Act::Video(C::Tracks)
                    } else {
                        Act::Close
                    },
                    w,
                    cx,
                )
            }))
            .on_key_down(cx.listener(|d, e: &KeyDownEvent, w, cx| {
                let Some(p) = &d.drive.player else { return };
                let cmd = match e.keystroke.key.as_str() {
                    "space" | "k" => C::Pause,
                    "left" => C::Skip(-10000),
                    "right" => C::Skip(10000),
                    "up" => C::Volume(p.volume + 5),
                    "down" => C::Volume(p.volume - 5),
                    "m" => C::Mute,
                    "l" => C::Tracks,
                    "f" => C::Fullscreen,
                    _ => return,
                };
                cx.stop_propagation();
                d.act(Act::Video(cmd), w, cx)
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |desk, e: &MouseUpEvent, _, cx| {
                    if let Some(p) = &mut desk.drive.player
                        && p.dragging.take() == Some(Slider::Time)
                    {
                        let pos =
                            (progress(f32::from(e.position.x), width) * p.duration as f32) as i64;
                        p.act(C::Seek(pos));
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |desk, event: &MouseMoveEvent, _, cx| {
                if let Some(p) = &mut desk.drive.player {
                    let x = f32::from(event.position.x);
                    let y = f32::from(event.position.y);
                    if !event.dragging() {
                        p.dragging = None
                    }
                    if p.dragging == Some(Slider::Volume) {
                        let volume = volume_at(x, width);
                        if p.volume != volume {
                            p.act(C::Volume(volume))
                        }
                    }
                    let target = (!p.tracks_open
                        && p.duration > 0
                        && (p.dragging == Some(Slider::Time)
                            || ((y - timeline).abs() <= 15.
                                && (MARGIN - 5. ..=width - MARGIN + 5.).contains(&x))))
                    .then(|| (x, preview(x, width, p.duration)));
                    p.move_cursor(target);
                    cx.notify();
                }
            }))
            .child(
                row()
                    .id("video-surface")
                    .size_full()
                    .justify_center()
                    .when_some(p.frame.clone(), |d, f| {
                        d.child(img(f).size_full().object_fit(ObjectFit::Contain))
                    })
                    .when(p.frame.is_none() || p.error, |d| {
                        d.child(
                            col()
                                .absolute()
                                .inset_0()
                                .items_center()
                                .justify_center()
                                .gap(px(14.))
                                .child(icon(if p.error { "alert" } else { "play" }, 38., 0xb3a7ff))
                                .child(text(
                                    if p.error {
                                        "Impossible de lire cette vidéo."
                                    } else {
                                        "Ouverture de la vidéo…"
                                    },
                                    16.,
                                    WHITE,
                                )),
                        )
                    }),
            )
            // Keep the click-to-pause hitbox separate from the controls, even
            // when a drag ends over the image.
            .child(
                div()
                    .id("toggle-surface")
                    .absolute()
                    .inset_0()
                    .when(p.show_controls(), |s| s.top(px(96.)).bottom(px(110.)))
                    .on_click(cx.listener(|d, e: &ClickEvent, w, cx| {
                        if d.drive.player.as_ref().is_some_and(|p| p.tracks_open) {
                            d.act(Act::Video(C::Tracks), w, cx);
                            return;
                        }
                        d.act(
                            Act::Video(if e.click_count() == 2 {
                                C::Fullscreen
                            } else {
                                C::Pause
                            }),
                            w,
                            cx,
                        )
                    })),
            );
        if !p.show_controls() {
            return frame;
        }
        let mut head = row()
            .absolute()
            .left_0()
            .top_0()
            .right_0()
            .h(px(119.))
            .pb(px(24.))
            .px(px(MARGIN))
            .gap(px(14.))
            .bg(linear_gradient(
                180.,
                linear_color_stop(rgba(0x080710ee), 0.),
                linear_color_stop(rgba(0x08071000), 1.),
            ))
            .child(
                button(cx, "back-s3", Act::Close)
                    .size(px(40.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgba(0xffffff40))
                    .bg(rgba(0x1714208c))
                    .hover(|s| s.bg(rgb(VIOLET)))
                    .child(icon("arrow-left", 21., WHITE))
                    .tooltip(|w, cx| Tooltip::new("Retour (Échap)").build(w, cx)),
            );
        head = head.child(
            col()
                .flex_1()
                .min_w_0()
                .gap(px(3.))
                .child(
                    text(
                        format!(
                            "ROTTENT    /    {}    ·    {}{}{}",
                            if p.request().is_some() { "S3" } else { "LOCAL" },
                            p.format,
                            if p.hardware.is_some() {
                                "    ·    "
                            } else {
                                ""
                            },
                            p.hardware.unwrap_or_default()
                        ),
                        11.,
                        0xd5ccff,
                    )
                    .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    text(p.title.clone(), 21., WHITE)
                        .truncate()
                        .font_weight(FontWeight::BOLD),
                ),
        );
        if let Some(percent) = p.preloaded {
            let limited = p.preload_limited;
            let (glyph, color, label) = if limited {
                ("alert", 0xffd49c, "Cache limité")
            } else if percent == 100 {
                ("check", 0x9ce8ca, "Préchargé")
            } else {
                ("cloud", 0xd5ccff, "Préchargé")
            };
            head = head.child(
                col()
                    .id("video-preload")
                    .debug_selector(|| "video-preload".into())
                    .flex_none()
                    .gap(px(7.))
                    .child(
                        row()
                            .gap(px(7.))
                            .child(icon(glyph, 16., color))
                            .child(text(label, 13., WHITE))
                            .child(
                                text(format!("{percent} %"), 13., color)
                                    .font_weight(FontWeight::SEMIBOLD),
                            ),
                    )
                    .child(
                        div()
                            .h(px(3.))
                            .rounded_full()
                            .bg(rgba(0xffffff40))
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(f32::from(percent) / 100.))
                                    .rounded_full()
                                    .bg(rgb(color)),
                            ),
                    )
                    .tooltip(move |w, cx| {
                        Tooltip::new(if limited {
                            "Préchargement interrompu. Les passages manquants seront chargés à la demande."
                        } else {
                            "Part de la vidéo disponible sans nouvelle requête S3"
                        })
                        .build(w, cx)
                    }),
            );
        }
        let bar = div()
            .absolute()
            .left(px(MARGIN))
            .right(px(MARGIN))
            .bottom(px(76.))
            .h(px(28.))
            .id("timeline")
            .debug_selector(|| "timeline".into())
            .cursor_pointer()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(11.))
                    .h(px(6.))
                    .bg(rgba(0xffffff4a))
                    .rounded_full()
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .w(relative(fraction))
                            .bg(rgb(0xa58aff)),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .left(relative(fraction))
                    .ml(px(-7.))
                    .top(px(7.))
                    .size(px(14.))
                    .rounded_full()
                    .bg(rgb(WHITE)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |d, e: &MouseDownEvent, _, cx| {
                    if let Some(p) = &mut d.drive.player {
                        let x = f32::from(e.position.x);
                        p.dragging = Some(Slider::Time);
                        p.move_cursor(Some((x, preview(x, width, p.duration))));
                        cx.notify();
                    }
                }),
            );
        let paused = p.paused || p.ended;
        let volume = p.volume as f32 / 100.;
        let actions = row()
            .absolute()
            .left(px(MARGIN))
            .right(px(MARGIN))
            .bottom(px(20.))
            .gap(px(11.))
            .child(
                button(cx, "toggle-play", Act::Video(C::Pause))
                    .size(px(46.))
                    .rounded_full()
                    .bg(rgb(WHITE))
                    .hover(|s| s.bg(rgb(PALE)))
                    .child(icon(
                        if paused { "video-play" } else { "video-pause" },
                        22.,
                        INK,
                    ))
                    .tooltip(|w, cx| Tooltip::new("Lecture / Pause (Espace)").build(w, cx)),
            )
            .child(control(
                cx,
                "rewind",
                "Reculer de 10 s (←)",
                C::Skip(-10000),
            ))
            .child(control(
                cx,
                "forward",
                "Avancer de 10 s (→)",
                C::Skip(10000),
            ))
            .child(text(time(p.position), 14., WHITE).font_weight(FontWeight::SEMIBOLD))
            .child(text(format!("/   {}", time(p.duration)), 14., 0xc9c5d8))
            .child(div().flex_1())
            .child(control(
                cx,
                if p.volume > 0 { "volume" } else { "muted" },
                "Couper / rétablir le son (M)",
                C::Mute,
            ))
            .child(
                row()
                    .id("volume-bar")
                    .w(px(90.))
                    .h(px(32.))
                    .cursor_pointer()
                    .child(
                        div()
                            .w_full()
                            .h(px(5.))
                            .rounded_full()
                            .bg(rgba(0xffffff40))
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(volume))
                                    .rounded_full()
                                    .bg(rgb(0xc3b4ff)),
                            ),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |d, e: &MouseDownEvent, w, cx| {
                            if let Some(p) = &mut d.drive.player {
                                p.dragging = Some(Slider::Volume)
                            }
                            let v = volume_at(f32::from(e.position.x), width);
                            d.act(Act::Video(C::Volume(v)), w, cx)
                        }),
                    ),
            )
            .child(
                button(cx, "play-rate", Act::Video(C::Rate))
                    .w(px(59.))
                    .h(px(32.))
                    .rounded(px(9.))
                    .bg(rgba(0xffffff23))
                    .hover(|s| s.bg(rgb(VIOLET)))
                    .child(text(
                        format!("{}×", SPEEDS[p.rate]).replace('.', ","),
                        14.,
                        WHITE,
                    ))
                    .tooltip(|w, cx| Tooltip::new("Vitesse de lecture").build(w, cx)),
            )
            .child(
                control(cx, "tracks", "Audio et sous-titres (L)", C::Tracks)
                    .debug_selector(|| "video-tracks".into())
                    .when(p.tracks_open, |s| s.bg(rgb(VIOLET))),
            )
            .child(control(cx, "fullscreen", "Plein écran (F)", C::Fullscreen));
        frame = frame
            .child(head)
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h(px(184.))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(rgba(0x07051200), 0.),
                        linear_color_stop(rgba(0x070512f5), 1.),
                    )),
            )
            .child(bar)
            .child(actions);
        if p.tracks_open {
            let menu = col()
                .absolute()
                .bottom(px(108.))
                .right(px(MARGIN))
                .w(px(474.))
                .p(px(14.))
                .occlude()
                .gap(px(10.))
                .rounded(px(18.))
                .shadow_xl()
                .bg(rgba(0x171421fc))
                .border_1()
                .border_color(rgba(0xffffff29))
                .child(
                    row()
                        .items_start()
                        .gap(px(14.))
                        .child(track_column(cx, TrackKind::Audio, &p.tracks.audio))
                        .child(track_column(cx, TrackKind::Subtitles, &p.tracks.subtitles)),
                )
                .when(p.track_failed, |d| {
                    d.child(text("Cette piste est indisponible.", 13., 0xffb7ac).px(px(8.)))
                });
            frame = frame.child(menu);
        } else if let Some((x, ms)) = p.hover {
            let picture = p.thumbnail(ms);
            let left = (x - 100.).clamp(10., width - 210.);
            frame = frame.child(
                col()
                    .absolute()
                    .left(px(left))
                    .bottom(px(113.))
                    .w(px(200.))
                    .p(px(4.))
                    .gap(px(5.))
                    .items_center()
                    .bg(rgb(0x181524))
                    .border_1()
                    .border_color(rgba(0xffffff4d))
                    .rounded(px(12.))
                    .shadow_lg()
                    .child(
                        row()
                            .w_full()
                            .h(px(106.))
                            .justify_center()
                            .rounded(px(8.))
                            .overflow_hidden()
                            .bg(rgb(0x0d0b16))
                            .map(|r| {
                                if let Some(f) = picture {
                                    r.child(
                                        img(f)
                                            .size_full()
                                            .object_fit(ObjectFit::Contain)
                                            .rounded(px(8.)),
                                    )
                                } else {
                                    r.child(icon("loader-circle", 19., 0xccbcff))
                                }
                            }),
                    )
                    .child(
                        text(time(ms), 12., WHITE)
                            .font_weight(FontWeight::SEMIBOLD)
                            .mb(px(2.)),
                    ),
            );
        }
        frame
    }
}

fn track_column(cx: &Context<Desk>, kind: TrackKind, list: &TrackList) -> Div {
    let (id, icon_name, title, empty) = match kind {
        TrackKind::Audio => ("audio-track", "volume", "Audio", "Aucune piste audio"),
        TrackKind::Subtitles => (
            "subtitle-track",
            "tracks",
            "Sous-titres",
            "Aucun sous-titre",
        ),
    };
    let mut items = col().id(id).max_h(px(216.)).overflow_y_scroll().gap(px(3.));
    if list.choices.is_empty() {
        items = items.child(text(empty, 13., 0xb7b2c8).px(px(9.)).py(px(8.)));
    }
    for (i, (track, label)) in list.choices.iter().enumerate() {
        let selected = Some(*track) == list.current;
        let hint = label.clone();
        items = items.child(
            button(cx, (id, i), Act::Video(C::Select(kind, *track)))
                .justify_start()
                .w_full()
                .h(px(36.))
                .px(px(9.))
                .gap(px(7.))
                .when(selected, |s| s.bg(rgb(0x483a7c)))
                .hover(|s| s.bg(rgb(0x393348)))
                .child(
                    text(label.clone(), 14., if selected { WHITE } else { 0xdad7e7 })
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(if selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        }),
                )
                .when(selected, |s| s.child(icon("check", 16., 0xcfc3ff)))
                .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx)),
        );
    }
    col()
        .flex_1()
        .min_w_0()
        .gap(px(10.))
        .child(
            row()
                .px(px(8.))
                .mt(px(3.))
                .gap(px(8.))
                .child(icon(icon_name, 17., 0xbdaaff))
                .child(text(title, 15., WHITE).font_weight(FontWeight::SEMIBOLD)),
        )
        .child(items)
}
