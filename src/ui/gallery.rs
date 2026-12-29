use super::*;

pub(super) fn controls(grid: bool, cx: &Context<Desk>) -> Div {
    let mut group = row().rounded(px(9.)).p(px(3.)).bg(rgb(SIDE));
    for (gallery, label, hint) in [
        (true, "gallery", "Affiches"),
        (false, "compact", "Liste détaillée"),
    ] {
        let color = if grid == gallery { DEEP } else { SUB };
        let mut glyph = col().gap(px(2.));
        if gallery {
            for _ in 0..2 {
                let square = || div().size(px(6.)).rounded(px(1.3)).bg(rgb(color));
                glyph = glyph.child(row().gap(px(2.)).child(square()).child(square()));
            }
        } else {
            for _ in 0..3 {
                glyph = glyph.child(
                    row()
                        .gap(px(3.))
                        .child(div().size(px(3.)).rounded_full().bg(rgb(color)))
                        .child(div().w(px(10.)).h(px(2.)).rounded_full().bg(rgb(color))),
                );
            }
        }
        group = group.child(
            button(cx, label, Act::SetGrid(gallery))
                .debug_selector(move || label.into())
                .w(px(34.))
                .h(px(26.))
                .rounded(px(7.))
                .when(grid == gallery, |b| b.bg(rgb(WHITE)).shadow_xs())
                .hover(|b| b.bg(rgb(PALE)))
                .tooltip(move |w, cx| Tooltip::new(hint).build(w, cx))
                .child(glyph),
        );
    }
    group
}

pub(super) fn loading(grid: bool, columns: usize, width: f32, height: f32) -> Div {
    let line = |fraction| {
        div()
            .rounded_full()
            .bg(rgb(0xddddef))
            .h(px(10.))
            .w(relative(fraction))
    };
    let mut rows = col().flex_none().gap(px(14.));
    if grid {
        for _ in 0..3 {
            rows = rows.child(row().gap(px(14.)).children((0..columns).map(|i| {
                col()
                    .w(px(width))
                    .h(px(height + 95.))
                    .gap(px(10.))
                    .child(
                        div()
                            .w_full()
                            .h(px(height))
                            .rounded(px(12.))
                            .bg(rgb(0xe4e4f5)),
                    )
                    .child(line(if i % 2 == 0 { 0.83 } else { 0.64 }))
                    .child(line(0.5))
                    .child(div().rounded_full().w(px(90.)).h(px(30.)).bg(rgb(SIDE)))
            })));
        }
    } else {
        for i in 0..12 {
            rows = rows.child(
                row()
                    .h(px(64.))
                    .px(px(15.))
                    .gap(px(16.))
                    .rounded(px(12.))
                    .bg(rgb(WHITE))
                    .child(
                        col()
                            .flex_1()
                            .gap(px(10.))
                            .child(line(if i % 2 == 0 { 0.76 } else { 0.61 }))
                            .child(line(0.38)),
                    )
                    .child(div().w(px(90.)).h(px(30.)).rounded_full().bg(rgb(SIDE))),
            );
        }
    }
    div()
        .size_full()
        .overflow_hidden()
        .pr(px(11.))
        .debug_selector(|| "catalog-loading".into())
        .child(rows.with_animation(
            "search-skeleton",
            Animation::new(Duration::from_millis(1400)).repeat(),
            |d, t| d.opacity(0.73 + 0.25 * (t * std::f32::consts::TAU).cos()),
        ))
}

fn placeholder(title: &str, kind: &str) -> Div {
    let palette = [
        (0x4c4088, 0x151633),
        (0x177d86, 0x0b253b),
        (0xab526e, 0x381d42),
        (0x2571ac, 0x151f42),
        (0xb66842, 0x422239),
        (0x437a66, 0x142937),
    ];
    let hash = title.bytes().fold(0usize, |acc, b| {
        acc.wrapping_mul(31).wrapping_add(b as usize)
    });
    let (a, b) = palette[hash % palette.len()];
    let letter = title
        .chars()
        .find(|c| c.is_alphanumeric())
        .unwrap_or('·')
        .to_uppercase()
        .to_string();
    col()
        .size_full()
        .rounded(px(12.))
        .relative()
        .items_center()
        .justify_center()
        .bg(linear_gradient(
            150.,
            linear_color_stop(rgb(a), 0.),
            linear_color_stop(rgb(b), 1.),
        ))
        .child(
            div()
                .absolute()
                .size(px(198.))
                .rounded_full()
                .border_1()
                .border_color(rgba(0xffffff21))
                .top(px(-64.))
                .right(px(-50.)),
        )
        .child(
            div()
                .absolute()
                .size(px(203.))
                .rounded_full()
                .bg(rgba(0xffffff0d))
                .bottom(px(-90.))
                .left(px(-63.)),
        )
        .child(text(letter, 62., WHITE).font_weight(FontWeight::BOLD))
        .child(div().w(px(28.)).h(px(2.)).bg(rgba(0xffffff77)).my(px(9.)))
        .child(text(kind.to_uppercase(), 11., WHITE).font_weight(FontWeight::SEMIBOLD))
}

fn badge(value: String) -> Div {
    row()
        .rounded(px(5.))
        .px(px(6.))
        .py(px(3.))
        .bg(rgba(0x120f28db))
        .child(text(value, 11., WHITE).font_weight(FontWeight::BOLD))
}

impl Desk {
    pub(super) fn poster_row(
        &mut self,
        start: usize,
        columns: usize,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let mut line = row().items_start().gap(px(14.));
        for i in start..start + columns {
            let Some(hit) = self.catalog.hits.get(i) else {
                break;
            };
            let picture = self.catalog.posters.for_hit(hit);
            let media = &hit.media;
            let name = hit.title.clone();
            let poster = div()
                .relative()
                .h(px(height))
                .w_full()
                .overflow_hidden()
                .rounded(px(12.))
                .bg(rgb(INK))
                .map(|poster| match picture {
                    Some(image) => poster.child(
                        img(image)
                            .size_full()
                            .rounded(px(12.))
                            .object_fit(ObjectFit::Cover),
                    ),
                    None => poster.child(placeholder(&media.title, media.kind)),
                })
                .child(
                    row()
                        .absolute()
                        .left(px(8.))
                        .right(px(8.))
                        .top(px(8.))
                        .gap(px(4.))
                        .when_some(media.quality.clone(), |r, q| r.child(badge(q)))
                        .child(div().flex_1())
                        .when_some(media.episode.clone(), |r, e| r.child(badge(e))),
                );
            let mut info = Vec::new();
            if let Some(year) = media.year {
                info.push(year.to_string());
            }
            if let Some(size) = hit.size {
                info.push(bytes(size));
            }
            if let Some(language) = &media.language {
                info.push(language.clone());
            }
            if info.is_empty()
                || (self.catalog.sources.len() > 1 && self.catalog.selected.is_none())
            {
                info.push(self.catalog.sources[hit.source].name.clone());
            }
            let details = col()
                .gap(px(3.))
                .w(px(width))
                .child(poster)
                .child(
                    text(media.title.clone(), 14.5, INK)
                        .w(px(width))
                        .mt(px(6.))
                        .font_weight(FontWeight::BOLD)
                        .truncate(),
                )
                .child(text(info.join(" · "), 12., SUB).w(px(width)).truncate())
                .id(("poster", i))
                .tooltip(move |w, cx| Tooltip::new(name.clone()).build(w, cx));
            let action = row()
                .justify_between()
                .gap(px(4.))
                .child(self.hit_action(i, cx))
                .when_some(hit.seeds, |r, n| {
                    r.child(
                        row()
                            .min_w_0()
                            .gap(px(2.))
                            .id(("seeds", i))
                            .tooltip(|w, cx| Tooltip::new("Seeders").build(w, cx))
                            .child(icon("arrow-up", 13., GREEN))
                            .child(
                                text(n.to_string(), 12., GREEN)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate(),
                            ),
                    )
                });
            line = line.child(
                col()
                    .w(px(width))
                    .flex_none()
                    .gap(px(8.))
                    .child(details)
                    .child(action),
            );
        }
        line
    }
}
