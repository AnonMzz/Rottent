use super::*;
use std::collections::VecDeque;

const WINDOW: Duration = Duration::from_secs(30);

pub(super) fn totals(items: &[Item]) -> [u64; 2] {
    items
        .iter()
        .filter_map(|i| i.live.as_ref())
        .fold([0u64; 2], |[down, up], p| {
            [down.saturating_add(p.download), up.saturating_add(p.upload)]
        })
}

#[derive(Default)]
pub(crate) struct Activity {
    samples: VecDeque<(Instant, [u64; 2])>,
}

impl Activity {
    pub(crate) fn record(&mut self, now: Instant, items: &[Item]) {
        if !items.iter().any(|i| i.live.is_some()) {
            self.samples.clear();
            return;
        }
        let rates = totals(items);
        // Keep the latest rates in each half-second interval. Multipart
        // receipts can arrive much more often than torrent progress reports.
        if let Some((at, latest)) = self.samples.back_mut()
            && now.duration_since(*at) < Duration::from_millis(500)
        {
            *latest = rates;
            return;
        }
        while self
            .samples
            .front()
            .is_some_and(|(at, _)| now.duration_since(*at) > WINDOW)
        {
            self.samples.pop_front();
        }
        self.samples.push_back((now, rates));
    }

    pub(super) fn view(&self, cx: &Context<Desk>) -> Div {
        let rates = self.samples.back().map(|s| s.1).unwrap_or_default();
        let legend = col()
            .w(px(144.))
            .flex_none()
            .gap(px(10.))
            .child(meter("Réception", "arrow-down", rates[0], VIOLET, PALE))
            .child(meter("Envoi", "arrow-up", rates[1], GREEN, MINT));

        let samples = self.samples.clone();
        let graph = canvas(
            move |bounds, window, cx| {
                let points = plot(&samples, bounds.inset(px(8.)));
                let hover = if points.len() > 1
                    && window.is_window_hovered()
                    && bounds.contains(&window.mouse_position())
                {
                    let x = window.mouse_position().x;
                    points
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, p)| (p[0].x - x).abs())
                        .map(|(i, p)| {
                            let (at, rates) = samples[i];
                            let age = samples.back().unwrap().0.duration_since(at);
                            (i, readout(p[0].x, bounds, age, rates, window, cx))
                        })
                } else {
                    None
                };
                (points, hover)
            },
            move |bounds, (points, hover), window, cx| {
                draw(
                    &points,
                    bounds.inset(px(8.)),
                    hover.as_ref().map(|(i, _)| *i),
                    window,
                );
                if let Some((_, mut bubble)) = hover {
                    bubble.paint(window, cx);
                }
            },
        )
        .size_full();
        row()
            .flex_1()
            .min_w_0()
            .gap(px(20.))
            .debug_selector(|| "transfer-activity".into())
            .child(legend)
            .child(
                div()
                    .id("activity-chart")
                    .debug_selector(|| "activity-chart".into())
                    .flex_1()
                    .min_w_0()
                    .h(px(90.))
                    .cursor(CursorStyle::Crosshair)
                    .on_mouse_move(cx.listener(|_, _, _, cx| cx.notify()))
                    .on_hover(cx.listener(|_, _, _, cx| cx.notify()))
                    .child(graph),
            )
    }
}

fn meter(label: &'static str, arrow: &'static str, value: u64, color: u32, tint: u32) -> Div {
    row()
        .gap(px(11.))
        .child(
            row()
                .size(px(34.))
                .rounded_full()
                .bg(rgb(tint))
                .justify_center()
                .child(icon(arrow, 19., color)),
        )
        .child(
            col()
                .gap(px(1.))
                .child(
                    text(label, 12.5, SUB)
                        .line_height(px(16.))
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(
                    text(format!("{}/s", bytes(value)), 18., INK)
                        .line_height(px(22.))
                        .font_weight(FontWeight::BOLD),
                ),
        )
}

fn readout(
    x: Pixels,
    bounds: Bounds<Pixels>,
    age: Duration,
    [down, up]: [u64; 2],
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let seconds = age.as_secs_f32().round() as u64;
    let when = if seconds == 0 {
        "En direct".into()
    } else {
        format!("−{seconds} s")
    };
    let mut tip = row()
        .gap(px(5.))
        .px(px(11.))
        .py(px(6.))
        .bg(rgb(INK))
        .rounded(px(9.))
        .shadow_sm()
        .child(text(when, 12., 0xd0cce6))
        .child(icon("arrow-down", 14., 0xb7a6ff))
        .child(text(format!("{}/s", bytes(down)), 12., WHITE))
        .child(icon("arrow-up", 14., 0x65efc5))
        .child(text(format!("{}/s", bytes(up)), 12., WHITE))
        .into_any_element();
    let size = tip.layout_as_root(
        size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
        w,
        cx,
    );
    let left = if x + size.width + px(12.) < bounds.right() {
        x + px(12.)
    } else {
        (x - size.width - px(12.)).max(bounds.left())
    };
    tip.prepaint_at(point(left, bounds.top()), w, cx);
    tip
}

type Pair = [Point<Pixels>; 2];

fn plot(samples: &VecDeque<(Instant, [u64; 2])>, bounds: Bounds<Pixels>) -> Vec<Pair> {
    let width = bounds.size.width;
    let height = bounds.size.height;
    if width <= px(0.) {
        return Vec::new();
    }
    let left = bounds.left();
    let bottom = bounds.bottom();
    let xy = |x, y| point(left + width * x, bottom - height * y);
    let (Some((first, _)), Some((last, _))) = (samples.front(), samples.back()) else {
        return Vec::new();
    };
    let span = last.duration_since(*first).as_secs_f32();
    let peak = samples
        .iter()
        .flat_map(|(_, rates)| rates)
        .max()
        .copied()
        .unwrap_or_default()
        .max(1) as f32;
    // Both series use the same vertical scale and the actual sample times.
    samples
        .iter()
        .map(|(at, rates)| {
            let x = if span > 0. {
                at.duration_since(*first).as_secs_f32() / span
            } else {
                1.
            };
            rates.map(|rate| xy(x, rate as f32 / peak))
        })
        .collect()
}

fn draw(points: &[Pair], bounds: Bounds<Pixels>, selected: Option<usize>, w: &mut Window) {
    let width = bounds.size.width;
    let height = bounds.size.height;
    if width <= px(0.) {
        return;
    }
    let left = bounds.left();
    let bottom = bounds.bottom();
    let xy = |x, y| point(left + width * x, bottom - height * y);
    let mut grid = PathBuilder::stroke(px(1.));
    for n in 0..=6 {
        let x = n as f32 / 6.;
        for j in 0..12 {
            grid.move_to(xy(x, j as f32 / 12.));
            grid.line_to(xy(x, (j as f32 + 0.5) / 12.));
        }
    }
    grid.move_to(xy(0., 0.));
    grid.line_to(xy(1., 0.));
    if let Ok(path) = grid.build() {
        w.paint_path(path, rgba(0x70679d28));
    }

    if points.is_empty() {
        return;
    }
    let focus = selected.unwrap_or(points.len() - 1);
    if selected.is_some() {
        w.paint_quad(fill(
            Bounds::new(
                point(points[focus][0].x, bottom - height),
                size(px(1.), height),
            ),
            rgba(0x41388665),
        ));
    }
    for (index, color) in [(0, VIOLET), (1, 0x10ac87)] {
        let mut line = PathBuilder::stroke(px(2.2));
        let mut area = PathBuilder::fill();
        let first = points[0][index];
        let last = points[points.len() - 1][index];
        line.move_to(first);
        area.move_to(first);
        // Keep steady slopes smooth without overshooting a measured peak.
        let tangent = |i: usize| {
            if i == 0 || i + 1 == points.len() {
                return 0.;
            }
            let slope = |i: usize| {
                let v = points[i + 1][index] - points[i][index];
                v.y / v.x
            };
            let (a, b) = (slope(i - 1), slope(i));
            if a * b > 0. { 2. * a * b / (a + b) } else { 0. }
        };
        for i in 1..points.len() {
            let from = points[i - 1][index];
            let to = points[i][index];
            let dx = (to.x - from.x) / 3.;
            let a = from + point(dx, dx * tangent(i - 1));
            let b = to - point(dx, dx * tangent(i));
            line.cubic_bezier_to(to, a, b);
            area.cubic_bezier_to(to, a, b);
        }
        area.line_to(point(last.x, bottom));
        area.line_to(point(first.x, bottom));
        area.close();
        if points.len() > 1 {
            if let Ok(path) = area.build() {
                w.paint_path(
                    path,
                    linear_gradient(
                        180.,
                        linear_color_stop(rgba((color << 8) | 0x38), 0.),
                        linear_color_stop(rgba((color << 8) | 0x02), 1.),
                    ),
                );
            }
            if let Ok(path) = line.build() {
                w.paint_path(path, rgb(color));
            }
        }
        let marker = points[focus][index];
        for (r, fill_color) in [
            (7., (color << 8) | 0x20),
            (4.5, 0xffffffff),
            (3., (color << 8) | 0xff),
        ] {
            let r = px(r);
            w.paint_quad(
                fill(
                    Bounds::new(marker - point(r, r), size(r * 2., r * 2.)),
                    rgba(fill_color),
                )
                .corner_radii(r),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Activity, plot};
    use crate::{model::Item, protocol::Progress};
    use gpui::{Bounds, point, px, size};
    use std::{
        collections::VecDeque,
        time::{Duration, Instant},
    };

    #[test]
    fn activity_combines_live_rates_and_drops_old_samples() {
        let start = Instant::now();
        let mut items = [1, 2].map(|n| {
            let mut item = Item::from_magnet(&format!("magnet:?xt=urn:btih:{n:040x}")).unwrap();
            item.progress(Progress {
                download: 30 * n,
                upload: 10 * n,
                ..Default::default()
            });
            item
        });
        let mut activity = Activity::default();
        activity.record(start, &items);
        assert_eq!(activity.samples[0].1, [90, 30]);
        items[1].idle();
        activity.record(start + Duration::from_millis(100), &items);
        assert_eq!(activity.samples.len(), 1);
        assert_eq!(activity.samples[0].1, [30, 10]);
        for i in 1..=90 {
            activity.record(start + Duration::from_secs(i), &items);
        }
        assert_eq!(activity.samples.len(), 31);
        items[0].idle();
        activity.record(start + Duration::from_secs(91), &items);
        assert!(activity.samples.is_empty());
    }

    #[test]
    fn chart_uses_one_scale_and_preserves_sample_times() {
        let start = Instant::now();
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(300.), px(80.)));
        let mut samples = VecDeque::from([(start, [0, 0])]);
        assert_eq!(plot(&samples, bounds)[0][0], point(px(300.), px(80.)));
        samples.push_back((start + Duration::from_secs(1), [40, 0]));
        samples.push_back((start + Duration::from_secs(3), [80, 40]));
        let points = plot(&samples, bounds);
        assert_eq!(points[1][0], point(px(100.), px(40.)));
        assert_eq!(points[2][1], point(px(300.), px(40.)));
        assert_eq!(points[2][0].y, px(0.));
    }
}
