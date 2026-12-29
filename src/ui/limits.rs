use super::*;

impl Desk {
    pub(super) fn limits_panel(&self, card: Div, cx: &Context<Self>) -> Div {
        let Some(form) = &self.transfer_form else {
            return card;
        };
        let field = |label, state: &Entity<InputState>, tab| {
            col()
                .flex_1()
                .min_w_0()
                .gap(px(6.))
                .child(text(label, 13., INK).font_weight(FontWeight::MEDIUM))
                .child(Input::new(state).tab_index(tab))
        };
        let section = |title: &'static str, hint: &'static str| {
            col()
                .w_full()
                .min_w_0()
                .gap(px(3.))
                .child(text(title, 15., INK).font_weight(FontWeight::SEMIBOLD))
                .child(
                    text(hint, 13., SUB)
                        .w_full()
                        .whitespace_normal()
                        .line_height(px(18.)),
                )
        };
        let on = !form.no_upload;
        card.p(px(24.))
            .gap(px(13.))
            .debug_selector(|| "transfer-panel".into())
            .child(section(
                "Torrents simultanés",
                "S3 suit le total. Si tout est vide, un seul torrent va vers S3.",
            ))
            .child(
                row()
                    .w_full()
                    .gap(px(16.))
                    .child(field("Total · de 1 à 99", &form.concurrent, 1))
                    .child(field("Dont vers S3", &form.s3_concurrent, 2)),
            )
            .child(div().h(px(1.)).bg(rgb(LINE)))
            .child(section(
                "Débits BitTorrent",
                "Laisse un champ vide pour un débit illimité.",
            ))
            .child(
                row()
                    .gap(px(16.))
                    .w_full()
                    .child(field("Réception · Kio/s", &form.download, 3))
                    .child(if on {
                        field("Envoi · Kio/s", &form.upload, 4)
                    } else {
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(6.))
                            .child(text("Envoi · Kio/s", 13., SUB))
                            .child(
                                row()
                                    .h(px(32.))
                                    .rounded(px(7.))
                                    .px(px(11.))
                                    .bg(rgb(SIDE))
                                    .child(text("Désactivé", 14., SUB)),
                            )
                    }),
            )
            .child(
                button(cx, "upload-setting", Act::PeerUpload)
                    .debug_selector(|| "toggle-upload".into())
                    .w_full()
                    .p(px(12.))
                    .rounded(px(13.))
                    .gap(px(12.))
                    .bg(rgb(WHITE))
                    .hover(|s| s.bg(rgb(SIDE)))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .child(
                                text("Partager avec les pairs", 14., INK)
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(
                                text("Les envois vers S3 restent actifs.", 12.5, SUB)
                                    .whitespace_normal(),
                            ),
                    )
                    .child(
                        row()
                            .flex_none()
                            .w(px(36.))
                            .h(px(21.))
                            .px(px(3.))
                            .rounded_full()
                            .bg(rgb(if on { VIOLET } else { 0xb3afc9 }))
                            .when(on, |s| s.justify_end())
                            .child(div().size(px(15.)).rounded_full().bg(rgb(WHITE))),
                    ),
            )
            .child(
                row()
                    .justify_end()
                    .gap(px(10.))
                    .child(pill(
                        cx,
                        "cancel-limits",
                        "close",
                        "Annuler",
                        Act::Close,
                        false,
                    ))
                    .child(
                        pill(
                            cx,
                            "apply-limits",
                            "check",
                            "Appliquer",
                            Act::ApplyLimits,
                            true,
                        )
                        .debug_selector(|| "apply-limits".into()),
                    ),
            )
    }
}
