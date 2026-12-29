use super::*;

const RED: u32 = 0xb33040;

fn option(
    cx: &Context<Desk>,
    name: &'static str,
    title: &'static str,
    detail: String,
    action: Act,
    checked: bool,
) -> impl IntoElement {
    let color = if checked { RED } else { DEEP };
    button(cx, name, action)
        .w_full()
        .p(px(13.))
        .gap(px(12.))
        .rounded(px(14.))
        .border_1()
        .border_color(rgb(if checked { 0xecabb3 } else { LINE }))
        .bg(rgb(if checked { 0xfff2f3 } else { WHITE }))
        .hover(move |s| s.border_color(rgb(color)))
        .child(
            row()
                .flex_none()
                .size(px(36.))
                .rounded(px(11.))
                .justify_center()
                .bg(rgb(if checked { 0xffdee3 } else { SIDE }))
                .child(icon(name, 19., color)),
        )
        .child(
            col()
                .flex_1()
                .min_w_0()
                .gap(px(3.))
                .child(
                    text(title, 14., if checked { RED } else { INK })
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(text(detail, 12.5, SUB).truncate()),
        )
        .child(
            row()
                .justify_center()
                .flex_none()
                .size(px(20.))
                .rounded(px(6.))
                .border_1()
                .border_color(rgb(if checked { RED } else { 0xbdb9d3 }))
                .bg(rgb(if checked { RED } else { WHITE }))
                .when(checked, |el| el.child(icon("check", 15., WHITE))),
        )
}

impl Desk {
    pub(super) fn removal_panel(&self, card: Div, cx: &Context<Self>) -> Div {
        let Some(r) = &self.removal else { return card };
        let Some(item) = self.library.items.iter().find(|i| i.id == r.id) else {
            return card;
        };
        let mut card = card.child(
            text(item.name.clone(), 16., INK)
                .font_weight(FontWeight::SEMIBOLD)
                .truncate(),
        );
        if let Some(status) = r.status() {
            return card.child(text(status, 14., SUB));
        }
        let danger = r.local || r.remote;
        let mut choices = col().gap(px(8.));
        if item.has_local_files() {
            choices = choices.child(option(
                cx,
                "folder",
                "Supprimer du disque",
                if item.finished {
                    "Fichiers de ce torrent".into()
                } else {
                    "Fichiers complets et partiels".into()
                },
                Act::RemoveLocal,
                r.local,
            ));
        }
        if let Some(target) = &item.cloud
            && !r.remote_removed
        {
            let alias = self.drive.label(target);
            let name = if alias == target.bucket {
                alias.to_owned()
            } else {
                format!("{alias}  ·  {}", target.bucket)
            };
            choices = choices.child(option(
                cx,
                "cloud",
                "Supprimer de S3",
                name,
                Act::RemoveRemote,
                r.remote,
            ));
        }
        if item.has_local_files() || item.cloud.is_some() {
            card = card.child(choices);
        }
        let (hint, label) = match (r.local, r.remote) {
            (false, false) => ("Les fichiers seront conservés.", "Retirer de la liste"),
            (true, true) => (
                "Les deux copies seront supprimées définitivement.",
                "Supprimer les deux",
            ),
            (true, false) => (
                "La copie locale sera supprimée définitivement.",
                "Supprimer du disque",
            ),
            (false, true) => (
                "Les fichiers de ce torrent seront supprimés de S3.",
                "Supprimer de S3",
            ),
        };
        card.child(text(hint, 13., if danger { RED } else { SUB }))
            .child(
                row()
                    .gap(px(10.))
                    .justify_end()
                    .child(
                        button(cx, "cancel-remove", Act::Close)
                            .h(px(42.))
                            .px(px(15.))
                            .rounded_full()
                            .hover(|s| s.bg(rgb(SIDE)))
                            .child(text("Annuler", 14., SUB).font_weight(FontWeight::SEMIBOLD)),
                    )
                    .child(
                        button(cx, "confirm-remove", Act::ConfirmRemoval)
                            .debug_selector(|| "confirm-remove".into())
                            .h(px(42.))
                            .px(px(19.))
                            .rounded_full()
                            .gap(px(8.))
                            .bg(rgb(if danger { RED } else { VIOLET }))
                            .hover(move |s| s.bg(rgb(if danger { 0x902436 } else { 0x5333e8 })))
                            .when(danger, |s| s.child(icon("bin", 16., WHITE)))
                            .child(text(label, 14., WHITE).font_weight(FontWeight::SEMIBOLD)),
                    ),
            )
    }
}
