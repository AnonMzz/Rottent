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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mood {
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
    energy: f32,
    gait: f32,
    phase: f32,
    gaze: (f32, f32),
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
                        if cat.mood == Mood::Nap && !cat.hover && cat.reaction.is_none() {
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
            energy: 0.,
            gait: 0.,
            phase: 0.,
            gaze: (0., 0.),
        }
    }

    pub fn react(&mut self, mood: Mood) {
        self.reaction = Some((mood, Instant::now()));
    }

    #[cfg(test)]
    pub fn is_petted(&self) -> bool {
        matches!(self.reaction, Some((Mood::Pet, _)))
    }
}

#[derive(Clone, Copy)]
struct Pose {
    t: f32,
    age: f32,
    mood: Mood,
    attention: f32,
    gait: f32,
    phase: f32,
    gaze: (f32, f32),
}

impl Render for Moka {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.start.elapsed().as_secs_f32();
        let dt = self.last.elapsed().as_secs_f32().min(0.06);
        self.last = Instant::now();
        let (mut mood, age) = self
            .reaction
            .map(|(m, start)| (m, start.elapsed().as_secs_f32()))
            .unwrap_or((self.mood, 99.));
        if age > 2.3 {
            self.reaction = None;
            mood = self.mood;
        }
        let follow = 1. - (-dt * 9.).exp();
        self.energy += ((self.hover as u8 as f32) - self.energy) * follow;
        let walk = match mood {
            Mood::Working => 1.,
            Mood::Connecting => 0.62,
            _ => 0.,
        };
        self.gait += (walk - self.gait) * (1. - (-dt * 5.).exp());
        self.phase += dt * (4.4 + self.gait * 2.5);
        let cursor = window.mouse_position();
        let vp = window.viewport_size();
        let mut gaze = (
            (cursor.x / vp.width * 2. - 1.).clamp(-1., 1.),
            (cursor.y / vp.height * 2. - 1.).clamp(-1., 1.),
        );
        if mood == Mood::Connecting {
            gaze = ((t * 3.).sin(), -0.65);
        }
        self.gaze.0 += (gaze.0 - self.gaze.0) * follow;
        self.gaze.1 += (gaze.1 - self.gaze.1) * follow;
        let pose = Pose {
            t,
            age,
            mood,
            attention: self.energy,
            gait: self.gait,
            phase: self.phase,
            gaze: self.gaze,
        };
        let scale = if self.compact { 0.40 } else { 0.92 };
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
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let mut pen = Pen {
                            window,
                            origin: bounds.origin,
                            scale,
                            dx: 0.,
                            dy: 0.,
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
        self.origin
            + point(
                px((274. + self.dx + c * u - s * v) * self.scale),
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

    // The hood and drawcords follow the chest, independently from the head.
    fn hood(&mut self, p: Pose, light: u32) {
        let swing = 3. * (p.phase - 0.8).sin() * p.gait + 1.4 * (p.t * 2.35).sin();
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

    fn shades(&mut self, p: Pose, light: u32) {
        // The lenses tip down on hover, revealing a pair of eyes following the pointer.
        let (gx, gy) = p.gaze;
        let happy = matches!(p.mood, Mood::Joy | Mood::Pet);
        let peek = if happy {
            (p.age * 8.).min(1.) * ((2.3 - p.age) * 5.).clamp(0., 1.)
        } else {
            p.attention
        };
        let shift = 15. * peek;
        if peek > 0.05 {
            for x in [252., 305.] {
                if happy {
                    self.shape(
                        light,
                        x - 10.,
                        115.,
                        &[Q(x, 96., x + 10., 115.), Q(x, 106., x - 10., 115.)],
                    );
                } else {
                    self.oval(INK, x, 113., 13., 8.);
                    self.oval(light, x + gx * 6., 113. + gy, 3., 6.);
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
        let glare = 5. * (p.t * 1.65).sin() + gx * 2.;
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
        let glint = ((p.t * 2.2).cos().max(0.)).powi(18) * 11.;
        if glint > 0.4 {
            let (x, y) = (232., 102.);
            self.shape(
                WHITE,
                x,
                y - glint,
                &[
                    Q(x + 1., y - 1., x + glint, y),
                    Q(x + 1., y + 1., x, y + glint),
                    Q(x - 1., y + 1., x - glint, y),
                    Q(x - 1., y - 1., x, y - glint),
                ],
            );
        }
        self.dy -= shift;
        let y = 139. + peek * 12.;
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

    fn draw(&mut self, p: Pose) {
        use Mood::*;
        let Pose {
            t,
            age,
            mood,
            attention,
            gait,
            phase,
            gaze: (gx, gy),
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
        let bob = breath * 2.3 - (phase * 2.).cos() * gait * 3.3;
        let (front_x, front_y) = stride(phase, gait);
        let (far_x, far_y) = stride(phase + std::f32::consts::PI, gait);
        let (hind_x, hind_y) = stride(phase + 0.38 * std::f32::consts::TAU, gait);
        let (back_x, back_y) = stride(phase + 0.88 * std::f32::consts::TAU, gait);
        let wag = (t * 2.5 + gait * phase.sin() * 0.35).sin() * (15. + attention * 9.)
            + 5. * (4.1 * t).cos();
        self.oval(0xdcd6f6, 239., 302., 94. - jump * 0.65, 5. - jump * 0.055);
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
        // Front leg and sock.
        let front = front_x * 24. - 22. * gait;
        let a = -front_y * 21. - attention * (1. - gait) * 7.;
        self.shape(
            0xa69bff,
            239.,
            215. + bob,
            &[
                Q(273. + front * 0.5, 266. + a, 294. + front, 293. + a),
                L(299. + front, 294. + a),
                Q(276. + front * 0.5, 266. + a, 239., 215. + bob),
            ],
        );
        self.shape(
            COAT,
            239.,
            215. + bob,
            &[
                Q(275. + front * 0.5, 266. + a, 294. + front, 291. + a),
                L(317. + front, 289. + a),
                Q(295. + front * 0.4, 247. + a, 283., 215. + bob),
            ],
        );
        self.shape(
            DARK,
            284. + front,
            277. + a,
            &[
                Q(293. + front, 278. + a, 298. + front, 269. + a),
                L(309. + front, 273. + a),
                L(321. + front, 291. + a),
                C(
                    339. + front,
                    306. + a,
                    302. + front,
                    307. + a,
                    296. + front,
                    296. + a,
                ),
            ],
        );
        self.dy += bob;
        self.hood(p, light);
        // Head tilt, independent ear flicks, and gaze.
        self.dx += gx * 3.;
        self.dy += gy * 2. - attention * 4.;
        self.angle = 0.035 * (t * 1.6).sin()
            + 0.16 * attention * gx
            + if happy { 0.12 * (age * 10.).sin() } else { 0. };
        let flick = ((t * 2.7).sin().max(0.)).powi(24) * 8.;
        let ear = if alarm { 16. } else { 0. };
        let left = 228. - flick - ear;
        let right = 319. + ear + ((t * 3.2).cos().max(0.)).powi(34) * 5.;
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
        self.shades(p, light);
        self.angle = 0.;
        if alarm {
            self.oval(INK, 280., 148., 3., 3.8);
            self.shape(DARK, 340., 64., &[L(351., 66.), L(341., 87.), L(337., 86.)]);
            self.oval(DARK, 337., 94., 3., 3.);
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
    }
}

#[cfg(test)]
mod tests {
    use super::stride;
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
