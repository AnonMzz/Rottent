// Moka is articulated directly on GPUI's canvas. Coordinates are in the
// drawing's local space. The face, glances and ears share a head transform.
use gpui::{prelude::*, *};
use std::time::{Duration, Instant};

const COAT: u32 = 0x5140b7;
const DARK: u32 = 0x201944;
const WHITE: u32 = 0xffffff;
const INK: u32 = 0x090a1b;
const NEON: u32 = 0x5effd6;
const LILAC: u32 = 0xbaacff;
const EYES: Point<f32> = point(278.5, 108.);
const PAW: Point<f32> = point(305., 287.);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Mood {
    #[default]
    Nap,
    Watching,
    Connecting,
    Working,
    Joy,
    Alarm,
    Pet,
}

pub struct Moka {
    start: Instant,
    last: Instant,
    reaction: Option<(Mood, Instant)>,
    pub mood: Mood,
    pub compact: bool,
    hover: bool,
    animation: Animation,
}

impl Moka {
    pub fn new(window: &Window, cx: &mut Context<Self>) -> Self {
        cx.spawn_in(window, async move |this, cx| {
            let mut delay = 16;
            loop {
                Timer::after(Duration::from_millis(delay)).await;
                let Ok(Ok(ms)) = cx.update(|window, cx| {
                    this.update(cx, |cat, cx| {
                        if !window.is_window_active() {
                            return 200;
                        }
                        cx.notify();
                        if cat.mood == Mood::Nap
                            && !cat.hover
                            && cat.animation.pose.attention < 0.02
                            && cat.reaction.is_none()
                        {
                            30
                        } else {
                            16
                        }
                    })
                }) else {
                    break;
                };
                delay = ms;
            }
        })
        .detach();
        let now = Instant::now();
        Self {
            start: now,
            last: now,
            reaction: None,
            compact: false,
            mood: Mood::Nap,
            hover: false,
            animation: Animation::default(),
        }
    }

    pub fn react(&mut self, mood: Mood) {
        self.reaction = Some((mood, Instant::now()));
    }

    #[cfg(test)]
    pub fn is_petted(&self) -> bool {
        matches!(self.reaction, Some((Mood::Pet, _)))
    }

    fn frame(&mut self, cursor: Option<Point<f32>>) -> Pose {
        let now = Instant::now();
        let t = (now - self.start).as_secs_f32();
        let dt = (now - self.last).as_secs_f32().min(0.06);
        self.last = now;
        self.reaction = self
            .reaction
            .filter(|&(_, start)| (now - start).as_secs_f32() <= 2.3);
        let (mood, age) = self
            .reaction
            .map(|(m, start)| (m, (now - start).as_secs_f32()))
            .unwrap_or((self.mood, 0.));
        self.animation.advance(t, dt, mood, age, cursor, self.hover)
    }
}

#[derive(Default)]
struct Animation {
    cursor: Option<Point<f32>>,
    last_move: f32,
    pose: Pose,
}

#[derive(Clone, Copy, Default)]
struct Pose {
    t: f32,
    age: f32,
    mood: Mood,
    attention: f32,
    gait: f32,
    phase: f32,
    gaze: Point<f32>,
    head: Point<f32>,
    paw: Point<f32>,
    sleep: f32,
    sparks: [Option<(Point<f32>, f32)>; 5],
}

impl Animation {
    fn advance(
        &mut self,
        t: f32,
        dt: f32,
        mood: Mood,
        age: f32,
        cursor: Option<Point<f32>>,
        hover: bool,
    ) -> Pose {
        let p = &mut self.pose;
        p.t = t;
        p.mood = mood;
        p.age = age;
        let ease = |rate: f32| 1. - (-dt * rate).exp();
        let over = hover && cursor.is_some();
        if cursor != self.cursor {
            self.last_move = t;
            self.cursor = cursor;
            if let Some(at) = cursor
                && over
                && mood != Mood::Alarm
                && p.sparks[0].is_none_or(|(prev, time)| {
                    t - time > 0.34
                        || (t - time > 0.04 && (prev.x - at.x).hypot(prev.y - at.y) > 8.)
                })
            {
                p.sparks.rotate_right(1);
                p.sparks[0] = Some((at, t));
            }
        }
        let idle = t - self.last_move;
        let tracking = cursor.is_some() && (over || idle < 2.4);
        let sleeping = mood == Mood::Nap && !over && idle > 6.;
        p.sleep += (u8::from(sleeping) as f32 - p.sleep) * ease(if sleeping { 2. } else { 14. });
        let peek = matches!(mood, Mood::Joy | Mood::Pet) || (tracking && mood != Mood::Alarm);
        p.attention += (u8::from(peek) as f32 - p.attention) * ease(if peek { 12. } else { 6. });

        // A soft radius around the bridge of the glasses avoids sudden flips
        // when the pointer crosses the face. The eyes lead the heavier head.
        let aim = if let Some(at) = cursor.filter(|_| tracking) {
            let d = at - EYES;
            d / d.x.hypot(d.y).hypot(44.)
        } else if mood == Mood::Connecting {
            point((t * 3.).sin(), -0.65)
        } else {
            Point::default()
        };
        p.gaze += (aim - p.gaze) * ease(23.);
        p.head += (p.gaze - p.head) * ease(8.);

        let walk = match mood {
            Mood::Working => 1.,
            Mood::Connecting => 0.62,
            _ => 0.,
        };
        p.gait += (walk - p.gait) * ease(5.);
        p.phase += dt * (4.4 + p.gait * 2.5);
        // Keep the walk cycle intact during transfers. At rest Moka can
        // reach for the pointer, then wave a paw when petted.
        let reach = if mood == Mood::Pet {
            point(18. + 19. * (age * 13.).sin(), -71. + 9. * (age * 13.).cos())
        } else if let Some(at) =
            cursor.filter(|_| over && matches!(mood, Mood::Nap | Mood::Watching))
        {
            let tap = 12. * (t * 6.).sin().max(0.).powi(4);
            point(at.x.clamp(223., 342.), at.y.clamp(214., 254.) - tap) - PAW
        } else {
            Point::default()
        };
        p.paw += (reach - p.paw) * ease(12.);
        *p
    }
}

fn local_cursor(mouse: Point<Pixels>, origin: Point<Pixels>, scale: f32) -> Point<f32> {
    (mouse - origin).map(|v| v / px(scale))
}

impl Render for Moka {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = if self.compact { 0.40 } else { 0.92 };
        let cat = cx.entity();
        div()
            .id("moka")
            .debug_selector(|| "moka".into())
            .relative()
            .cursor_pointer()
            .flex_none()
            .w(px(380. * scale))
            .h(px(328. * scale))
            .on_hover(cx.listener(|cat, over, _, cx| {
                cat.hover = *over;
                cx.notify();
            }))
            .on_click(cx.listener(|cat, _, _, cx| {
                cat.react(Mood::Pet);
                cx.notify();
            }))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        // Layout, scrolling and the compact banner all change the origin.
                        let mouse = window.mouse_position();
                        let inside = window.is_window_hovered()
                            && Bounds::new(Point::default(), window.viewport_size())
                                .contains(&mouse);
                        let cursor = inside.then(|| local_cursor(mouse, bounds.origin, scale));
                        cat.update(cx, |cat, _| cat.frame(cursor))
                    },
                    move |bounds, pose, window, _| {
                        let mut pen = Pen {
                            window,
                            origin: bounds.origin,
                            scale,
                            dx: 0.,
                            dy: 0.,
                            lean: 0.,
                            angle: 0.,
                        };
                        pen.draw(pose);
                    },
                )
                .size_full(),
            )
    }
}

enum Segment {
    L(f32, f32),
    Q(f32, f32, f32, f32),
    C(f32, f32, f32, f32, f32, f32),
}
use Segment::*;

struct Pen<'w> {
    window: &'w mut Window,
    origin: Point<Pixels>,
    scale: f32,
    dx: f32,
    dy: f32,
    lean: f32,
    angle: f32,
}

// The cat faces right. A planted paw moves left relative to the body
// at constant speed. It only travels right during the lifted part of a step.
fn stride(phase: f32, gait: f32) -> (f32, f32) {
    let cycle = (phase / std::f32::consts::TAU).rem_euclid(1.);
    if cycle < 0.58 {
        ((1. - 2. * cycle / 0.58) * gait, 0.)
    } else {
        let t = (cycle - 0.58) / 0.42;
        let progress = t * t * (3. - 2. * t);
        (
            (2. * progress - 1.) * gait,
            (std::f32::consts::PI * t).sin().powi(2) * gait,
        )
    }
}

impl Pen<'_> {
    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        let (s, c) = self.angle.sin_cos();
        // Pivot at the base of the skull.
        let u = x - 274.;
        let v = y - 152.;
        // Shift the shoulders, keeping the planted feet fixed.
        let lean = self.lean * ((281. - y) / 76.).clamp(0., 1.);
        self.origin
            + point(
                px((274. + self.dx + lean + c * u - s * v) * self.scale),
                px((152. + self.dy + c * v + s * u) * self.scale),
            )
    }

    fn shape(&mut self, color: u32, x: f32, y: f32, segments: &[Segment]) {
        let mut path = PathBuilder::fill();
        path.move_to(self.at(x, y));
        for segment in segments {
            match *segment {
                L(x, y) => path.line_to(self.at(x, y)),
                Q(a, b, x, y) => path.curve_to(self.at(x, y), self.at(a, b)),
                C(a, b, c, d, x, y) => {
                    path.cubic_bezier_to(self.at(x, y), self.at(a, b), self.at(c, d))
                }
            }
        }
        path.close();
        if let Ok(p) = path.build() {
            self.window.paint_path(p, rgb(color));
        }
    }

    fn oval(&mut self, col: u32, x: f32, y: f32, w: f32, h: f32) {
        let (a, b) = (w * 0.552285, h * 0.552285);
        self.shape(
            col,
            x + w,
            y,
            &[
                C(x + w, y + b, x + a, y + h, x, y + h),
                C(x - a, y + h, x - w, y + b, x - w, y),
                C(x - w, y - b, x - a, y - h, x, y - h),
                C(x + a, y - h, x + w, y - b, x + w, y),
            ],
        );
    }

    fn sparkle(&mut self, color: u32, x: f32, y: f32, r: f32) {
        let k = r * 0.16;
        self.shape(
            color,
            x,
            y - r,
            &[
                Q(x + k, y - k, x + r, y),
                Q(x + k, y + k, x, y + r),
                Q(x - k, y + k, x - r, y),
                Q(x - k, y - k, x, y - r),
            ],
        );
    }

    fn effects(&mut self, p: &Pose) {
        if p.sleep > 0.02 {
            for i in 0..3 {
                let v = (p.t * 0.39 + i as f32 / 3.).fract();
                let r = 10. * p.sleep * (v * std::f32::consts::PI).sin();
                let x = 209. - 38. * v + 5. * (v * 8.).sin();
                let y = 116. - 97. * v;
                self.shape(
                    0x8876eb,
                    x - r,
                    y - r,
                    &[
                        L(x + r, y - r),
                        L(x + r, y - r * 0.6),
                        L(x - r * 0.4, y + r * 0.6),
                        L(x + r, y + r * 0.6),
                        L(x + r, y + r),
                        L(x - r, y + r),
                        L(x - r, y + r * 0.6),
                        L(x + r * 0.4, y - r * 0.6),
                        L(x - r, y - r * 0.6),
                    ],
                );
            }
        }
        // Particles stay in canvas space, independent of the head and jumps.
        for &(at, born) in p.sparks.iter().flatten() {
            let v = (p.t - born) / 0.34;
            if v < 1. {
                let r = 6. * (1. - v);
                let color = if (born * 12.).sin() > 0. {
                    0x9078ff
                } else {
                    0x27dbb6
                };
                self.sparkle(
                    color,
                    at.x.clamp(7., 373.),
                    (at.y - 17. * v).clamp(7., 321.),
                    r,
                );
            }
        }
    }

    // The hood and drawcords follow the chest, independently from the head.
    fn hood(&mut self, p: &Pose, light: u32) {
        let swing = 3. * (p.phase - 0.8).sin() * p.gait
            + 1.4 * (p.t * 2.35).sin()
            + 5. * (p.head.x - p.gaze.x);
        self.shape(
            INK,
            237.,
            138.,
            &[
                C(217., 147., 201., 153., 192., 177.),
                Q(185., 192., 204., 203.),
                L(226., 195.),
                Q(246., 211., 286., 218.),
                Q(319., 203., 318., 173.),
                L(304., 139.),
            ],
        );
        self.shape(
            0x282354,
            232.,
            146.,
            &[
                Q(207., 158., 199., 183.),
                Q(212., 169., 232., 171.),
                Q(244., 184., 273., 185.),
                Q(251., 172., 232., 146.),
            ],
        );
        self.shape(
            0x7464ed,
            192.,
            177.,
            &[Q(208., 147., 230., 145.), Q(209., 155., 192., 177.)],
        );
        self.shape(
            0x383174,
            218.,
            178.,
            &[
                Q(260., 194., 309., 166.),
                Q(302., 186., 278., 191.),
                L(268., 202.),
                Q(236., 198., 218., 178.),
            ],
        );
        self.shape(
            0x7966fa,
            230.,
            151.,
            &[
                Q(278., 174., 311., 148.),
                L(308., 163.),
                Q(271., 180., 230., 151.),
            ],
        );
        for (x, y) in [(255., 209.), (303., 201.)] {
            self.shape(
                0xbab5fc,
                x,
                178.,
                &[L(x + 2., 178.), L(x + swing + 2., y), L(x + swing, y)],
            );
            self.shape(
                light,
                x + swing - 1.,
                y - 6.,
                &[
                    L(x + swing + 3., y - 6.),
                    L(x + swing + 3., y + 2.),
                    L(x + swing - 1., y + 2.),
                ],
            );
        }
        let x = 280. + swing;
        self.oval(light, x, 180., 12., 12.);
        self.shape(
            INK,
            x - 6.,
            174.,
            &[
                L(x + 1., 180.),
                L(x - 6., 186.),
                L(x - 6., 182.),
                L(x - 3., 180.),
                L(x - 6., 178.),
            ],
        );
        self.shape(
            INK,
            x,
            183.,
            &[L(x + 7., 183.), L(x + 7., 186.), L(x, 186.)],
        );
    }

    fn shades(&mut self, p: &Pose, light: u32) {
        let happy = matches!(p.mood, Mood::Joy | Mood::Pet);
        let peek = p.attention;
        let shift = 18. * peek;
        if peek > 0.05 {
            // Stagger a single blink and a quick double blink.
            let cycle = p.t % 8.7;
            let open = ((cycle - 2.8)
                .abs()
                .min((cycle - 7.).abs())
                .min((cycle - 7.26).abs())
                / 0.105)
                .clamp(0.08, 1.);
            for x in [252., 305.] {
                if happy {
                    self.shape(
                        light,
                        x - 10.,
                        115.,
                        &[Q(x, 96., x + 10., 115.), Q(x, 106., x - 10., 115.)],
                    );
                } else {
                    let y = EYES.y;
                    let iris = x + p.gaze.x * 7.;
                    let height = y + p.gaze.y * 3. * open;
                    self.oval(INK, x, y, 14., 9.5 * open);
                    self.oval(light, iris, height, 5.8, 6. * open);
                    self.oval(INK, iris, height, 2.2, 4.3 * open);
                    self.oval(WHITE, iris + 2., height - 2.7 * open, 1.7, 1.7 * open);
                }
            }
        }
        self.dy += shift;
        self.shape(
            INK,
            217.,
            101.,
            &[
                Q(242., 98., 272., 104.),
                Q(278., 106., 284., 104.),
                Q(306., 99., 333., 101.),
                L(332., 110.),
                L(328., 113.),
                Q(325., 136., 303., 136.),
                Q(286., 136., 282., 115.),
                Q(278., 111., 274., 115.),
                Q(269., 136., 252., 136.),
                Q(231., 136., 227., 114.),
                L(218., 111.),
            ],
        );
        self.shape(
            0xaf9aff,
            217.,
            101.,
            &[Q(245., 97., 272., 104.), Q(248., 101., 217., 104.)],
        );
        self.shape(
            0xaf9aff,
            284.,
            104.,
            &[
                Q(305., 98., 333., 101.),
                L(332., 104.),
                Q(311., 101., 284., 104.),
            ],
        );
        self.shape(
            0x1b2045,
            232.,
            107.,
            &[
                Q(249., 104., 269., 109.),
                Q(268., 132., 251., 131.),
                Q(234., 131., 232., 107.),
            ],
        );
        self.shape(
            0x181b3a,
            287.,
            109.,
            &[
                Q(304., 105., 324., 107.),
                Q(321., 131., 304., 131.),
                Q(290., 131., 287., 109.),
            ],
        );
        // An oblique double reflection glides across the smoked glass.
        let glare = 4. * (p.t * 1.65).sin() + p.gaze.x * 4.;
        let x = 251. + glare;
        self.shape(
            0x4d527e,
            x,
            107.,
            &[L(x + 9., 108.), L(x - 3., 130.), L(x - 10., 127.)],
        );
        self.shape(
            0x9295cd,
            x + 12.,
            108.,
            &[L(x + 15., 109.), L(x + 4., 129.), L(x + 1., 130.)],
        );
        self.shape(
            0x33395d,
            307. + glare,
            107.,
            &[
                L(315. + glare, 107.),
                L(302. + glare, 130.),
                L(295. + glare, 127.),
            ],
        );
        self.oval(light, 223., 106.5, 2., 1.5);
        self.oval(light, 328., 106.5, 1.8, 1.5);
        // Terminal prompt on the right lens, with a blinking cursor.
        self.shape(
            light,
            295.,
            111.,
            &[
                L(304., 117.),
                L(295., 124.),
                L(295., 120.),
                L(299., 117.),
                L(295., 115.),
            ],
        );
        if p.t % 1.3 < 0.93 || p.mood == Mood::Alarm {
            self.shape(
                light,
                304.,
                121.,
                &[L(314., 121.), L(314., 124.), L(304., 124.)],
            );
        }
        let glint = ((p.t * 2.2).cos().max(0.)).powi(18) * 11. * (1. - p.sleep);
        if glint > 0.4 {
            self.sparkle(WHITE, 232., 102., glint);
        }
        self.dy -= shift;
        let y = 139. + peek * 15.;
        self.shape(WHITE, 275., y, &[L(285., y), Q(280., y + 10., 275., y)]);
        if p.mood != Mood::Alarm && peek < 0.5 {
            self.shape(
                INK,
                279.,
                y + 5.,
                &[
                    Q(284., y + 9., 291., y + 3.),
                    Q(288., y + 13., 279., y + 5.),
                ],
            );
        }
    }

    fn foreleg(&mut self, p: &Pose, bob: f32) {
        let (step, height) = stride(p.phase, p.gait);
        let reach = p.paw * (1. - p.gait);
        let lift = (-reach.y / 35.).clamp(0., 1.);
        let offset = point(step * 24. - 22. * p.gait, -height * 21.) + reach;
        let hand = PAW + offset;
        let elbow = point(
            283. + offset.x * 0.48 - 7. * lift,
            260. - height * 13. - 9. * lift,
        );
        let (ex, ey) = (elbow.x, elbow.y);
        let (x, y) = (hand.x, hand.y);

        // Bend the elbow first, then rotate the forearm toward the paw.
        self.shape(
            COAT,
            239.,
            215. + bob,
            &[
                Q(ex - 25., ey - 12., ex - 13., ey + 8.),
                L(ex + 14., ey - 5.),
                Q(ex + 7., ey - 21., 283., 215. + bob),
            ],
        );
        self.oval(COAT, ex, ey, 15., 15.);
        let d = hand - elbow;
        let n = point(-d.y, d.x) / d.x.hypot(d.y).max(1.);
        self.shape(
            COAT,
            ex + 15. * n.x,
            ey + 15. * n.y,
            &[
                L(x + 12. * n.x, y + 12. * n.y),
                L(x - 12. * n.x, y - 12. * n.y),
                L(ex - 15. * n.x, ey - 15. * n.y),
            ],
        );
        self.shape(
            0xa69bff,
            239.,
            215. + bob,
            &[
                Q(ex - 22., ey + 1., ex - 10., ey + 12.),
                Q(ex - 25., ey + 4., 239., 215. + bob),
            ],
        );

        // The sock turns toward the viewer, revealing the pads.
        let side = 1. - lift;
        if side > 0.01 {
            self.shape(
                DARK,
                x - 21. * side,
                y - 10. * side,
                &[
                    Q(x - 12. * side, y - 9. * side, x - 7. * side, y - 18. * side),
                    L(x + 4. * side, y - 14. * side),
                    L(x + 16. * side, y + 4. * side),
                    C(
                        x + 34. * side,
                        y + 19. * side,
                        x - 3. * side,
                        y + 20. * side,
                        x - 9. * side,
                        y + 9. * side,
                    ),
                ],
            );
        }
        if lift > 0.01 {
            let r = lift.sqrt();
            self.oval(DARK, x, y, 20. * r, 19. * r);
            self.oval(0xfc9ecc, x, y + 5. * r, 8. * lift, 6. * lift);
            for i in [-1_f32, 0., 1.] {
                self.oval(
                    0xffbbd8,
                    x + i * 10. * r,
                    y - (9. - i.abs() * 4.) * r,
                    3.5 * lift,
                    4. * lift,
                );
            }
        }
    }

    fn draw(&mut self, p: Pose) {
        use Mood::*;
        let Pose {
            t,
            age,
            mood,
            attention,
            gait,
            phase,
            head,
            sleep,
            ..
        } = p;
        let happy = matches!(mood, Joy | Pet);
        let alarm = mood == Alarm;
        let light = match mood {
            Alarm => 0xff567e,
            Connecting => 0xffbd62,
            Pet | Joy => 0xff9dda,
            _ => NEON,
        };
        let jump = if happy {
            (age * 7.).sin().max(0.) * 37. * (-age * 1.35).exp()
        } else if alarm {
            27. * (age * 9.).sin().max(0.) * (-age * 3.).exp()
        } else {
            0.
        };
        let breath = (t * 2.35).sin();
        let bob = breath * (2.3 + sleep * 1.6) + sleep * 6. - (phase * 2.).cos() * gait * 3.3;
        let (far_x, far_y) = stride(phase + std::f32::consts::PI, gait);
        let (hind_x, hind_y) = stride(phase + 0.38 * std::f32::consts::TAU, gait);
        let (back_x, back_y) = stride(phase + 0.88 * std::f32::consts::TAU, gait);
        let wag = ((t * 2.5 + gait * phase.sin() * 0.35).sin() * (15. + attention * 9.)
            + 5. * (4.1 * t).cos())
            * (1. - 0.8 * sleep)
            + 27. * sleep
            + head.y * 12.
            - 12. * attention;
        self.oval(0xdcd6f6, 239., 302., 94. - jump * 0.65, 5. - jump * 0.055);
        self.lean = 9. * head.x;
        self.dy = -jump;
        self.dx = if alarm {
            7. * (age * 41.).sin() * (-age * 2.).exp()
        } else {
            0.
        };

        // Flexible tail. The control points near the pelvis lag the tip.
        let curl = 7. * (t * 2. - 0.9).sin();
        let tip = wag * 0.8;
        self.shape(
            COAT,
            162.,
            225. + bob,
            &[
                C(121., 247. + curl, 104., 247. + curl, 86., 218. + wag),
                L(57., 233. + tip),
                C(73., 264. + wag, 110., 276. + curl, 163., 244. + bob),
            ],
        );
        self.shape(
            DARK,
            86.5,
            219. + wag,
            &[
                C(73., 193. + wag, 48., 200. + tip, 57., 233. + tip),
                Q(65., 236. + tip, 79., 237. + wag),
                L(83., 229. + wag),
            ],
        );

        self.shape(
            light,
            85.,
            217. + wag,
            &[L(89., 224. + wag), L(82., 241. + wag), L(76., 237. + wag)],
        );

        // Far legs are one half-stride ahead of their nearer counterparts.
        let back = back_x * 24.;
        let b = -back_y * 16.;
        self.shape(
            DARK,
            202.,
            225. + bob,
            &[
                L(233., 248. + bob),
                L(202. + back, 289. + b),
                Q(199. + back, 296. + b, 190. + back, 295. + b),
                L(179. + back, 290. + b),
                L(187. + back, 265. + b),
            ],
        );
        let far = far_x * 24.;
        let f = -far_y * 18.;
        self.shape(
            DARK,
            278.,
            218. + bob,
            &[
                L(302., 236. + bob),
                L(290. + far, 282. + f),
                Q(311. + far, 301. + f, 276. + far, 296. + f),
                Q(266. + far, 295. + f, 271. + far, 279. + f),
            ],
        );
        // Torso, shoulder and near hind leg.
        self.shape(
            COAT,
            148.,
            227. + bob,
            &[
                C(156., 163. + bob, 236., 189. + bob, 243., 149. + bob),
                L(302., 146. + bob),
                C(329., 186. + bob, 311., 212. + bob, 302., 256. + bob),
                C(270., 247. + bob, 218., 275. + bob, 184., 266. + bob),
                Q(146., 259. + bob, 148., 227. + bob),
            ],
        );
        let hind = hind_x * 24.;
        let h = -hind_y * 18.;
        self.shape(
            0xa69bff,
            210.,
            222. + bob,
            &[
                Q(230., 250. + bob, 204. + hind, 267. + h),
                Q(193. + hind, 279. + h, 199. + hind, 293. + h),
                L(195. + hind, 296. + h),
                Q(187. + hind, 280. + h, 200. + hind, 265. + h),
                Q(226., 251. + bob, 210., 222. + bob),
            ],
        );
        self.shape(
            COAT,
            148.,
            227. + bob,
            &[
                C(149., 203. + bob, 196., 188. + bob, 213., 224. + bob),
                Q(225., 249. + bob, 203. + hind, 266. + h),
                Q(191. + hind, 278. + h, 195. + hind, 290. + h),
                L(169. + hind, 291. + h),
                C(168. + hind, 263. + h, 146., 260. + bob, 148., 227. + bob),
            ],
        );
        self.shape(
            DARK,
            168. + hind,
            281. + h,
            &[
                Q(182. + hind, 280. + h, 187. + hind, 271. + h),
                L(194. + hind, 281. + h),
                L(194. + hind, 288. + h),
                C(
                    210. + hind,
                    302. + h,
                    195. + hind,
                    305. + h,
                    174. + hind,
                    300. + h,
                ),
                Q(169. + hind, 299. + h, 168. + hind, 281. + h),
            ],
        );
        self.dy += bob;
        self.hood(&p, light);
        self.dy -= bob;
        self.foreleg(&p, bob);
        // Head tilt, independent ear flicks, and gaze.
        self.dx += head.x * 7. - 5. * sleep;
        self.dy += bob + head.y * 11. - attention * 3. + sleep * (10. + 2. * breath);
        self.angle = 0.035 * (t * 1.6).sin()
            + 0.17 * head.x
            + 0.18 * sleep
            + if happy { 0.12 * (age * 10.).sin() } else { 0. };
        let flick = ((t * 2.7).sin().max(0.)).powi(24) * 8.;
        let ear = if alarm {
            16.
        } else {
            10. * sleep - 3. * attention
        };
        let left = 228. - flick - ear + 9. * p.gaze.x.min(0.);
        let right = 319. + ear + ((t * 3.2).cos().max(0.)).powi(34) * 5. + 9. * p.gaze.x.max(0.);
        self.shape(
            COAT,
            225.,
            106.,
            &[
                L(left, 74. + ear),
                Q(left + 1., 64. + ear, left + 9., 69. + ear),
                L(256., 81.),
                Q(275., 74., 291., 81.),
                L(right - 9., 69. + ear),
                Q(right - 1., 64. + ear, right, 74. + ear),
                L(322., 106.),
                C(346., 151., 296., 162., 274., 162.),
                C(246., 162., 202., 150., 225., 106.),
            ],
        );
        self.shape(
            DARK,
            235.,
            93.,
            &[L(left + 9., 81. + ear * 0.6), L(245., 86.)],
        );
        self.shape(
            DARK,
            303.,
            86.,
            &[L(right - 9., 81. + ear * 0.6), L(312., 93.)],
        );
        // A violet rim on the ears and a strip of shadow beneath the frames.
        self.shape(
            LILAC,
            225.,
            106.,
            &[
                L(left, 74. + ear),
                Q(left + 1., 64. + ear, left + 9., 69. + ear),
                L(256., 81.),
                L(left + 10., 73. + ear),
                Q(left + 4., 70. + ear, left + 4., 77. + ear),
            ],
        );
        self.shape(
            0x816ffe,
            291.,
            81.,
            &[
                L(right - 9., 69. + ear),
                Q(right - 1., 64. + ear, right, 74. + ear),
                L(322., 106.),
                L(right - 4., 77. + ear),
                Q(right - 4., 71. + ear, right - 10., 74. + ear),
            ],
        );
        self.shape(
            0x342681,
            219.,
            119.,
            &[Q(237., 159., 289., 161.), Q(219., 163., 219., 119.)],
        );
        self.shape(DARK, 263., 80., &[Q(266., 78., 272., 78.), L(271., 93.)]);
        self.shape(DARK, 278., 78., &[Q(282., 78., 286., 80.), L(280., 90.)]);
        for (x, sign) in [(232., -1.), (319., 1.)] {
            self.shape(
                LILAC,
                x,
                135.,
                &[L(x + sign * 17., 135.), L(x + sign * 18., 138.)],
            );
            self.shape(
                LILAC,
                x,
                139.,
                &[L(x + sign * 14., 143.), L(x + sign * 14., 146.)],
            );
        }
        self.shades(&p, light);
        if alarm {
            self.oval(INK, 280., 148., 3., 3.8);
        }
        self.angle = 0.;
        self.lean = 0.;
        self.dx = 0.;
        self.dy = 0.;
        if alarm {
            self.shape(DARK, 343., 32., &[L(354., 34.), L(344., 55.), L(340., 54.)]);
            self.oval(DARK, 340., 62., 3., 3.);
        }
        if happy {
            for i in 0..8 {
                let v = ((age - i as f32 * 0.125) / 1.31).clamp(0., 1.);
                let r = (v * std::f32::consts::PI).sin() * 10.;
                if r < 0.2 {
                    continue;
                }
                let x = 266. + (i as f32 * 2.4).sin() * (56. + 46. * v);
                let y = 96. - 96. * v;
                self.shape(
                    if i % 2 == 0 { 0xf05eaa } else { 0x8675ff },
                    x,
                    y + r,
                    &[
                        C(
                            x - 2. * r,
                            y - r * 0.4,
                            x - 0.6 * r,
                            y - 1.6 * r,
                            x,
                            y - 0.6 * r,
                        ),
                        C(x + 0.6 * r, y - 1.6 * r, x + 2. * r, y - r * 0.4, x, y + r),
                    ],
                );
            }
        }
        self.effects(&p);
    }
}

#[cfg(test)]
mod tests {
    use super::{Animation, EYES, Mood, Point, local_cursor, point, px, stride};

    #[test]
    fn eyes_lead_the_head_in_both_layouts() {
        for (origin, scale) in [
            (point(px(325.), px(92.)), 0.92),
            (point(px(32.), px(120.)), 0.4),
        ] {
            for direction in [point(-1., 1.), point(1., -1.)] {
                let at = origin + (EYES + direction * 80.).map(|v| px(v * scale));
                let cursor = local_cursor(at, origin, scale);
                let mut animation = Animation::default();
                let p = animation.advance(1., 0.03, Mood::Watching, 0., Some(cursor), false);
                assert!(p.gaze.x * direction.x > 0. && p.gaze.y * direction.y > 0.);
                assert!(p.head.x * direction.x > 0. && p.head.x.abs() < p.gaze.x.abs());
                assert!(p.attention > 0. && p.paw == Point::default());
            }
        }
    }

    #[test]
    fn movement_wakes_moka_and_play_does_not_replace_the_walk() {
        let mut a = Animation::default();
        let dt = 1. / 60.;
        let at = Some(point(340., 135.));
        for i in 0..120 {
            a.advance(7. + dt * i as f32, dt, Mood::Nap, 0., None, false);
        }
        assert!(a.pose.sleep > 0.95);
        for i in 0..30 {
            a.advance(9. + dt * i as f32, dt, Mood::Nap, 0., at, true);
        }
        assert!(a.pose.sleep < 0.01 && a.pose.attention > 0.95);
        assert!(a.pose.paw.x > 30. && a.pose.paw.y < -60.);
        for i in 0..90 {
            a.advance(9.5 + dt * i as f32, dt, Mood::Working, 0., at, true);
        }
        assert!(a.pose.gait > 0.99 && a.pose.paw.y.abs() < 0.01);
        assert!(a.pose.gaze.x > 0. && a.pose.attention > 0.95);
    }

    #[test]
    fn paws_swing_forward_only_when_lifted() {
        for offset in [0., 0.38, 0.5, 0.88] {
            for i in 1..=1000 {
                let phase = (offset + i as f32 / 1000.) * std::f32::consts::TAU;
                let (x, y) = stride(phase, 1.);
                let (next, _) = stride(phase + 0.0001, 1.);
                if y > 0.01 {
                    assert!(next > x);
                }
                if y == 0. && x.abs() < 0.99 {
                    assert!(next < x);
                }
            }
        }
    }
}
