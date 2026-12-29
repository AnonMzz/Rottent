mod activity;
mod limits;
mod removal;
mod video;
pub(crate) use activity::Activity;
mod cards;
mod catalog;
mod drive;
mod gallery;
use super::*;
use gpui_component::{
    input::Input,
    scroll::{Scrollbar, ScrollbarShow},
    tooltip::Tooltip,
};

const PAPER: u32 = 0xf9faff;
const SIDE: u32 = 0xeeeefb;
const INK: u32 = 0x201c39;
const SUB: u32 = 0x5e5a76;
const LINE: u32 = 0xe0dfef;
const VIOLET: u32 = 0x684bfb;
const DEEP: u32 = 0x412aa6;
const PALE: u32 = 0xe8e3ff;
const GREEN: u32 = 0x19735d;
const MINT: u32 = 0xe4f3ed;
const WHITE: u32 = 0xffffff;

fn row() -> Div {
    div().flex().flex_row().items_center()
}
fn col() -> Div {
    div().flex().flex_col()
}

fn icon(name: &'static str, side: f32, color: u32) -> Svg {
    let dir = match name {
        "plus" | "close" | "search" | "arrow-up" | "arrow-down" | "arrow-right" | "folder"
        | "folder-open" | "chevron-up" | "chevron-down" | "chevron-right" | "settings-2"
        | "file" | "loader-circle" | "arrow-left" | "globe" | "check" => "icons",
        _ => "art",
    };
    svg()
        .path(format!("{dir}/{name}.svg"))
        .size(px(side))
        .flex_none()
        .text_color(rgb(color))
}

fn text(label: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .text_color(rgb(color))
        .child(label.into())
}

fn button(cx: &Context<Desk>, id: impl Into<ElementId>, action: Act) -> Stateful<Div> {
    row()
        .id(id)
        .cursor_pointer()
        .justify_center()
        .rounded(px(9.))
        .flex_none()
        .active(|s| s.opacity(0.7).relative().top(px(1.)))
        .on_click(cx.listener(move |desk, _, window, cx| {
            cx.stop_propagation();
            desk.act(action, window, cx);
        }))
}

fn tool(
    cx: &Context<Desk>,
    id: impl Into<ElementId>,
    name: &'static str,
    hint: &'static str,
    action: Act,
) -> Stateful<Div> {
    button(cx, id, action)
        .debug_selector(|| name.to_string())
        .hover(|s| s.bg(rgb(SIDE)))
        .size(px(34.))
        .child(icon(name, 18., SUB))
        .tooltip(move |window, cx| Tooltip::new(hint).build(window, cx))
}

fn pill(
    cx: &Context<Desk>,
    id: &'static str,
    name: &'static str,
    label: &'static str,
    action: Act,
    filled: bool,
) -> Stateful<Div> {
    let (bg, fg, border, hover) = if filled {
        (VIOLET, WHITE, VIOLET, 0x5333e8)
    } else {
        (WHITE, INK, LINE, 0xf1edff)
    };
    button(cx, id, action)
        .debug_selector(|| name.to_string())
        .h(px(42.))
        .rounded_full()
        .px(px(19.))
        .gap(px(8.))
        .bg(rgb(bg))
        .border_1()
        .border_color(rgb(border))
        .shadow_xs()
        .hover(move |s| s.bg(rgb(hover)))
        .child(icon(name, 17., if filled { WHITE } else { DEEP }))
        .child(text(label, 14., fg).font_weight(FontWeight::SEMIBOLD))
}

fn appear(div: Div, id: impl Into<ElementId>, travel: f32) -> impl IntoElement {
    div.with_animation(
        id,
        Animation::new(Duration::from_millis(380)),
        move |d, t| {
            // GPUI's animation clock uses wall time. Keep layout stable for synthetic input.
            let t = if cfg!(test) { 1. } else { t };
            let v = 1. - t;
            d.relative()
                .top(px(travel * v.powi(3) * (1. - 3.5 * t)))
                .opacity((t * 3.).min(1.))
        },
    )
}

pub(super) fn bytes(n: u64) -> String {
    let mut v = n as f64;
    let mut unit = "o";
    for next in ["Ko", "Mo", "Go", "To"] {
        if v < 1024. {
            break;
        }
        v /= 1024.;
        unit = next;
    }
    if v < 10. && unit != "o" {
        format!("{v:.1} {unit}").replace('.', ",")
    } else {
        format!("{v:.0} {unit}")
    }
}

impl Filter {
    fn accepts(self, item: &Item, desk: &Desk) -> bool {
        match self {
            Self::All => true,
            Self::Running => {
                item.active() && (desk.online() || desk.reconnect.is_some()) && !desk.queued(item)
            }
            Self::Queued => desk.queued(item),
            Self::Paused => item.paused,
            Self::Done => item.finished,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::All => "Tous",
            Self::Running => "En cours",
            Self::Queued => "En attente",
            Self::Paused => "En pause",
            Self::Done => "Terminés",
        }
    }
}

impl Desk {
    fn queued(&self, item: &Item) -> bool {
        item.active()
            && self.online()
            && item.live.is_none()
            && !item.card.running
            && !self.drive.uploading(&item.id)
    }

    fn retry_countdown(&self) -> Option<u64> {
        self.reconnect
            .as_ref()
            .filter(|_| self.engine.is_none())
            .map(|r| r.remaining_secs)
    }

    fn vpn_button(&self, cx: &Context<Self>) -> Stateful<Div> {
        let pending = self.session_pending_or_connected() && !self.online();
        let online = self.online();
        let label: SharedString = if let Some(seconds) = self.retry_countdown() {
            format!("Reconnexion dans {seconds} s").into()
        } else if self.reconnect.is_some() {
            "Reconnexion…".into()
        } else if pending {
            "Connexion…".into()
        } else if self.library.direct {
            if online {
                "Connexion directe · VPN désactivé".into()
            } else {
                "Connexion directe interrompue".into()
            }
        } else if online {
            "VPN connecté · Coupe-circuit actif".into()
        } else if self.profile.is_some() {
            "VPN déconnecté".into()
        } else {
            "VPN ou connexion directe".into()
        };
        let badge = if pending {
            icon("loader-circle", 19., VIOLET)
                .with_animation(
                    "spinner",
                    Animation::new(Duration::from_millis(1200)).repeat(),
                    |s, t| s.with_transformation(Transformation::rotate(percentage(t))),
                )
                .into_any_element()
        } else if self.library.direct {
            icon("globe", 19., 0x965311).into_any_element()
        } else {
            icon(
                if online { "shield" } else { "vpn" },
                19.,
                if online { GREEN } else { INK },
            )
            .into_any_element()
        };
        button(cx, "vpn", Act::Show(Panel::Vpn))
            .debug_selector(|| "vpn".into())
            .size(px(36.))
            .rounded_full()
            .when(online, |s| s.bg(rgb(MINT)))
            .when(!online && !pending, |s| s.bg(rgb(SIDE)))
            .when(self.library.direct && !pending, |s| s.bg(rgb(0xffefd7)))
            .hover(|s| s.bg(rgb(PALE)))
            .child(badge)
            .tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
    }

    fn network_selector(&self, cx: &Context<Self>) -> Div {
        let mut choices = row().p(px(4.)).gap(px(4.)).bg(rgb(SIDE)).rounded(px(13.));
        for (direct, id, label, glyph) in [
            (false, "mode-vpn", "VPN", "shield"),
            (true, "mode-direct", "Sans VPN", "globe"),
        ] {
            let selected = self.library.direct == direct;
            let color = if selected { DEEP } else { SUB };
            let action = if selected {
                Act::Show(Panel::Vpn)
            } else if direct {
                Act::Show(Panel::ConfirmDirect)
            } else {
                Act::EnableVpn
            };
            choices = choices.child(
                button(cx, id, action)
                    .debug_selector(move || id.into())
                    .flex_1()
                    .h(px(36.))
                    .gap(px(7.))
                    .when(selected, |s| s.bg(rgb(WHITE)).shadow_xs())
                    .when(!selected, |s| s.hover(|s| s.bg(rgb(PALE))))
                    .child(icon(glyph, 16., color))
                    .child(text(label, 14., color).font_weight(FontWeight::SEMIBOLD)),
            );
        }
        choices
    }

    fn header(&self, cx: &Context<Self>) -> Div {
        if self.drive.visible && self.drive.form.is_none() && self.drive.config.is_some() {
            return div();
        }
        let vpn = self.vpn_button(cx);
        let storage = self.drive.config.as_ref().map_or_else(
            || "Configurer S3 / R2".to_owned(),
            |cfg| format!("Stockage S3 · {}", cfg.label()),
        );
        let header = row()
            .h(px(68.))
            .pl(px(33.))
            .pr(px(24.))
            .flex_none()
            .gap(px(11.))
            .when(!self.drive.visible && !self.catalog.visible, |r| {
                r.child(text("Rottent", 22., INK).font_weight(FontWeight::EXTRA_BOLD))
            })
            .when(self.drive.visible || self.catalog.visible, |r| {
                let back = if self.drive.visible {
                    Act::Cloud(cloud::Action::Back)
                } else {
                    Act::Explore
                };
                let title = self
                    .drive
                    .config
                    .as_ref()
                    .filter(|_| self.drive.visible && self.drive.form.is_some())
                    .map_or("Bibliothèque", cloud::Config::label);
                r.child(
                    button(cx, "back-library", back)
                        .debug_selector(|| "arrow-left".into())
                        .h(px(36.))
                        .gap(px(8.))
                        .px(px(9.))
                        .hover(|s| s.bg(rgb(SIDE)))
                        .child(icon("arrow-left", 19., DEEP))
                        .child(
                            text(title.to_owned(), 15., DEEP)
                                .max_w(px(280.))
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                )
            })
            .child(div().flex_1())
            .when(!self.drive.visible, |r| {
                r.child(
                    button(cx, "cloud", Act::Cloud(cloud::Action::Open))
                        .debug_selector(|| "s3".into())
                        .size(px(36.))
                        .rounded_full()
                        .when(self.drive.config.is_some(), |s| s.bg(rgb(PALE)))
                        .hover(|s| s.bg(rgb(SIDE)))
                        .child(icon("cloud", 20., DEEP))
                        .tooltip(move |w, cx| Tooltip::new(storage.clone()).build(w, cx)),
                )
            })
            .child(vpn)
            .when(!self.drive.visible && !self.catalog.visible, |r| {
                r.child(div().mx(px(4.)).h(px(20.)).w(px(1.)).bg(rgb(LINE)))
            })
            .when(!self.drive.visible && !self.catalog.visible, |r| {
                r.child(
                    pill(
                        cx,
                        "explore",
                        "globe",
                        "Trouver des torrents",
                        Act::Explore,
                        false,
                    )
                    .debug_selector(|| "explore".into())
                    .tooltip(|w, cx| {
                        Tooltip::new(if cfg!(windows) {
                            "Rechercher dans les sources Torznab et RSS  Ctrl+K"
                        } else {
                            "Rechercher dans les sources Torznab et RSS  ⌘K"
                        })
                        .build(w, cx)
                    }),
                )
            })
            .when(
                !self.drive.visible && !self.catalog.visible && !self.library.items.is_empty(),
                |r| {
                    r.child(pill(
                        cx,
                        "add",
                        "plus",
                        "Ajouter",
                        Act::Show(Panel::Add),
                        true,
                    ))
                },
            );
        let mut tabs = row()
            .h(px(52.))
            .px(px(33.))
            .gap(px(25.))
            .border_b_1()
            .border_color(rgb(LINE));
        for (i, filter) in [
            Filter::All,
            Filter::Running,
            Filter::Queued,
            Filter::Paused,
            Filter::Done,
        ]
        .into_iter()
        .enumerate()
        {
            let count = self
                .library
                .items
                .iter()
                .filter(|item| filter.accepts(item, self))
                .count();
            let active = self.filter == filter;
            if filter == Filter::Queued && count == 0 && !active {
                continue;
            }
            let col = if active { VIOLET } else { SUB };
            let tab = button(cx, ("filter", i), Act::Filter(filter))
                .debug_selector(move || filter.title().into())
                .h_full()
                .relative()
                .gap(px(7.))
                .hover(|s| s.opacity(0.7))
                .child(text(filter.title(), 14., col).font_weight(FontWeight::SEMIBOLD))
                .child(text(count.to_string(), 12., col).font_weight(FontWeight::MEDIUM))
                .when(active, |d| {
                    d.child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .h(px(2.5))
                            .bg(rgb(VIOLET))
                            .with_animation(
                                ("indicator", self.transition),
                                Animation::new(Duration::from_millis(310)),
                                |d, t| d.w(relative(1. - (1. - t).powi(3))),
                            ),
                    )
                });
            tabs = tabs.child(tab);
        }
        col().flex_none().child(header).when(
            !self.drive.visible && !self.catalog.visible && !self.library.items.is_empty(),
            |d| {
                d.child(
                    tabs.child(div().flex_1())
                        .when(self.search, |d| {
                            d.child(
                                div()
                                    .w(px(160.))
                                    .child(Input::new(&self.query).cleanable(true)),
                            )
                        })
                        .child(tool(
                            cx,
                            "search",
                            if self.search { "close" } else { "filter" },
                            if self.search {
                                "Fermer le filtre"
                            } else if cfg!(windows) {
                                "Filtrer les transferts  Ctrl+F"
                            } else {
                                "Filtrer les transferts  ⌘F"
                            },
                            Act::Search,
                        )),
                )
            },
        )
    }

    fn footer(&self, cx: &Context<Self>) -> Div {
        let destination = self.folder.root.display().to_string();
        let label = if self.folder.root == self.folder.default_root {
            "Documents/Rotten".to_owned()
        } else {
            self.folder
                .root
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| destination.clone())
        };
        row()
            .h(px(52.))
            .flex_none()
            .px(px(25.))
            .gap(px(7.))
            .bg(rgba(0xffffffbd))
            .border_t_1()
            .border_color(rgba(0x41388612))
            .child(
                button(cx, "updates", Act::Show(Panel::Updates))
                    .debug_selector(|| "updates".into())
                    .h(px(30.))
                    .gap(px(5.))
                    .px(px(8.))
                    .when(self.update_archive().is_some(), |b| b.bg(rgb(MINT)))
                    .hover(|b| b.bg(rgb(PALE)))
                    .child(icon(
                        if self.update_archive().is_some() {
                            "done"
                        } else {
                            "refresh"
                        },
                        15.,
                        DEEP,
                    ))
                    .child(text(
                        if self.updates.busy() {
                            "Mise à jour…"
                        } else if self.pending_install().is_some() {
                            "À la fermeture"
                        } else if self.update_archive().is_some() {
                            "ZIP prêt"
                        } else {
                            "Mises à jour"
                        },
                        13.,
                        DEEP,
                    )),
            )
            .child(
                button(cx, "limits", Act::Show(Panel::Transfers))
                    .debug_selector(|| "transfer-limits".into())
                    .gap(px(6.))
                    .h(px(30.))
                    .px(px(8.))
                    .hover(|s| s.bg(rgb(PALE)))
                    .child(icon("settings-2", 16., DEEP))
                    .child(text("Transferts", 13., DEEP)),
            )
            .child(div().flex_1())
            .child(
                button(cx, "downloads", Act::Open(None))
                    .px(px(7.))
                    .h(px(32.))
                    .gap(px(8.))
                    .hover(|s| s.bg(rgb(SIDE)))
                    .child(icon("folder", 17., INK))
                    .child(
                        text(label, 13., INK)
                            .max_w(px(182.))
                            .truncate()
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .tooltip(move |w, cx| {
                        Tooltip::new(format!("Ouvrir {destination}")).build(w, cx)
                    }),
            )
            .child(
                button(cx, "destination", Act::Show(Panel::Destination))
                    .debug_selector(|| "destination".into())
                    .px(px(8.))
                    .h(px(30.))
                    .gap(px(5.))
                    .hover(|s| s.bg(rgb(PALE)))
                    .child(icon("settings-2", 15., DEEP))
                    .child(text("Modifier", 13., DEEP).font_weight(FontWeight::MEDIUM))
                    .tooltip(|w, cx| {
                        Tooltip::new("Changer le dossier de destination").build(w, cx)
                    }),
            )
    }

    fn welcome(&self, title: &'static str, hint: &'static str, actions: Div) -> Div {
        row()
            .size_full()
            .relative()
            .justify_center()
            .gap(px(30.))
            .px(px(30.))
            .pb(px(42.))
            .child(
                col()
                    .w(px(380.))
                    .min_w_0()
                    .child(text(title, 28., INK).font_weight(FontWeight::BOLD))
                    .child(text(hint, 15., SUB).mt(px(7.)))
                    .child(actions.mt(px(23.))),
            )
            .child(moka::view(&self.cat, 0.92))
    }

    fn empty(&self, cx: &Context<Self>) -> Div {
        let file = pill(
            cx,
            "file",
            "fileadd",
            "Ouvrir un .torrent",
            Act::Browse(false),
            true,
        );
        let link = pill(
            cx,
            "magnet",
            "magnet",
            "Lien magnet",
            Act::Show(Panel::Add),
            false,
        );
        self.welcome(
            "On télécharge quoi ?",
            "Glisse un fichier .torrent ici ou ajoute un lien magnet.",
            row().gap(px(12.)).child(file).child(link),
        )
    }

    fn empty_transfers(&self, filtered: bool, cx: &Context<Self>) -> Div {
        let (title, hint) = match (self.filter, filtered) {
            (_, true) => (
                "Aucun nom ne correspond",
                "Essaie un autre nom ou efface le filtre de cet onglet.",
            ),
            (Filter::Queued, _) => (
                "La file est vide",
                "Aucun transfert n’attend qu’une place se libère.",
            ),
            (Filter::Paused, _) => (
                "Rien en pause",
                "Les transferts que tu mets en pause apparaîtront ici.",
            ),
            (Filter::Done, _) => (
                "Pas encore de fichier prêt",
                "Tu retrouveras ici tes téléchargements terminés.",
            ),
            _ => (
                "Rien en cours",
                "Démarre ou reprends un transfert pour suivre sa progression ici.",
            ),
        };
        let (art, label, action) = if filtered {
            ("close", "Effacer le filtre", Act::Search)
        } else {
            (
                "arrow-left",
                "Voir tous les transferts",
                Act::Filter(Filter::All),
            )
        };
        self.welcome(
            title,
            hint,
            row().child(
                pill(cx, "empty-action", art, label, action, false)
                    .debug_selector(|| "empty-action".into()),
            ),
        )
    }

    // Both clipped lists use tracked offsets. Only one handle moves per event,
    // including when a peer table slides under a stationary pointer mid-swipe.
    fn scroll_list(
        &mut self,
        peers: Option<&ScrollHandle>,
        event: &ScrollWheelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        let now = cx.background_executor().now();
        let target = match &self.scroll_gesture {
            Some((position, last, handle))
                if !matches!(event.touch_phase, TouchPhase::Started)
                    && *position == event.position
                    && now.saturating_duration_since(*last) < Duration::from_millis(150)
                    && handle.max_offset().height > px(0.) =>
            {
                handle.clone()
            }
            _ => peers
                .filter(|handle| handle.max_offset().height > px(0.))
                .unwrap_or(&self.library_scroll)
                .clone(),
        };
        let mut offset = target.offset();
        let delta = event.delta.pixel_delta(window.line_height()).y;
        let y = (offset.y + delta).clamp(-target.max_offset().height, px(0.));
        if y != offset.y {
            offset.y = y;
            target.set_offset(offset);
            cx.notify();
        }
        self.scroll_gesture = Some((event.position, now, target));
    }

    fn show_activity(&self) -> bool {
        self.online() && self.library.items.iter().any(Item::active)
    }

    fn transfer_summary(&self, cx: &Context<Self>) -> Div {
        if self.show_activity() {
            return self.activity.view(cx);
        }
        let active = self.library.items.iter().any(Item::active);
        let (title, hint) = if self.library.direct
            && !self.online()
            && (active || self.session_pending_or_connected())
        {
            if self.session_pending_or_connected() {
                (
                    "Connexion directe…",
                    "Les transferts reprendront dès que la connexion sera prête.",
                )
            } else {
                (
                    "Connexion interrompue",
                    "Clique sur le globe pour relancer la connexion directe.",
                )
            }
        } else if self.reconnect.is_some() {
            (
                "VPN interrompu",
                "Les transferts reprendront automatiquement dès que le tunnel sera prêt.",
            )
        } else if self.engine.is_some() && !self.online() {
            (
                "Connexion à OpenVPN…",
                "Les transferts attendent le tunnel.",
            )
        } else if active && !self.online() {
            (
                "En attente du VPN",
                "Clique sur le bouclier pour choisir le VPN ou la connexion directe.",
            )
        } else if self
            .library
            .items
            .iter()
            .any(|i| i.failure == Some(Failure::DiskFull))
        {
            (
                "Disque plein",
                "Libère de l’espace, puis clique sur « Reprendre ».",
            )
        } else if self.library.items.iter().any(|i| i.failure.is_some()) {
            (
                "Un transfert a échoué",
                "Vérifie le torrent et l’espace disque, puis relance-le.",
            )
        } else if self.library.items.iter().all(|i| i.finished) {
            ("Tout est téléchargé !", "Tes fichiers sont prêts à ouvrir.")
        } else {
            (
                "Moka fait une pause",
                "Reprends un téléchargement quand tu veux.",
            )
        };
        col()
            .flex_1()
            .gap(px(5.))
            .child(text(title, 18., INK).font_weight(FontWeight::SEMIBOLD))
            .child(text(hint, 13., SUB))
    }

    fn library_view(&self, cx: &Context<Self>) -> Div {
        let query = if self.search {
            self.query.read(cx).value().trim().to_lowercase()
        } else {
            String::new()
        };
        let items: Vec<_> = self
            .library
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| {
                self.filter.accepts(i, self)
                    && (query.is_empty() || i.name.to_lowercase().contains(&query))
            })
            .collect();
        if self.library.items.is_empty() {
            return self.empty(cx);
        }
        if items.is_empty() {
            return div()
                .relative()
                .size_full()
                .child(
                    img("art/sky.svg")
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Fill)
                        .opacity(0.65),
                )
                .child(self.empty_transfers(!query.is_empty(), cx));
        }
        let banner = row()
            .w_full()
            .flex_none()
            .gap(px(15.))
            .pb(px(12.))
            .child(self.transfer_summary(cx))
            .child(moka::view(&self.cat, 0.4));
        let list = col()
            .id("list")
            .gap(px(14.))
            .size_full()
            .overflow_hidden()
            .track_scroll(&self.library_scroll)
            .pb(px(16.))
            .children(items.into_iter().map(|(i, item)| self.item(i, item, cx)));
        col()
            .size_full()
            .px(px(32.))
            .on_scroll_wheel(cx.listener(|d, e, window, cx| d.scroll_list(None, e, window, cx)))
            .child(banner)
            .child(
                div().relative().flex_1().min_h_0().child(list).child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right(px(-25.))
                        .w(px(14.))
                        .debug_selector(|| "library-scrollbar".into())
                        .child(
                            Scrollbar::vertical(&self.library_scroll)
                                .id("torrent-scroll")
                                .scrollbar_show(ScrollbarShow::Always),
                        ),
                ),
            )
    }

    fn alert(&self, cx: &Context<Self>) -> Div {
        row()
            .occlude()
            .gap(px(11.))
            .p(px(12.))
            .rounded(px(15.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(LINE))
            .flex_none()
            .child(
                row()
                    .size(px(32.))
                    .flex_none()
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(0xffedec))
                    .child(icon("alert", 18., 0xa33545)),
            )
            .child(
                text(self.message.clone().unwrap_or_default(), 14., INK)
                    .whitespace_normal()
                    .line_height(px(19.))
                    .flex_1()
                    .min_w_0(),
            )
            .child(tool(cx, "dismiss", "close", "Fermer", Act::Dismiss).size(px(26.)))
    }

    fn panel(&self, panel: Panel, cx: &Context<Self>) -> Div {
        let (heading, glyph) = match panel {
            Panel::Removal => ("Retirer le torrent ?", "bin"),
            Panel::Transfers => ("Transferts", "settings-2"),
            Panel::Updates => ("Mises à jour", "refresh"),
            Panel::Storage => ("Où enregistrer le torrent ?", "download"),
            Panel::Destination => ("Dossier de destination", "folder"),
            Panel::Indexer(None) => ("Ajouter une source", "globe"),
            Panel::Indexer(Some(_)) => ("Modifier la source", "settings-2"),
            Panel::Add => ("Ajouter un torrent", "magnet"),
            Panel::Vpn => (
                "Connexion réseau",
                if self.library.direct {
                    "globe"
                } else {
                    "shield"
                },
            ),
            Panel::ConfirmDirect => ("Utiliser la connexion directe ?", "globe"),
        };
        let mut card = col()
            .occlude()
            .w(px(462.))
            .p(px(26.))
            .gap(px(16.))
            .rounded(px(21.))
            .bg(rgb(PAPER))
            .shadow_xl()
            .child(
                row()
                    .gap(px(12.))
                    .child(
                        row()
                            .justify_center()
                            .size(px(38.))
                            .rounded(px(12.))
                            .bg(rgb(PALE))
                            .child(icon(glyph, 20., DEEP)),
                    )
                    .child(
                        text(heading, 21., INK)
                            .font_weight(FontWeight::BOLD)
                            .flex_1(),
                    )
                    .when(
                        self.removal.as_ref().is_none_or(|r| r.status().is_none()),
                        |el| el.child(tool(cx, "close", "close", "Fermer", Act::Close)),
                    ),
            );
        match panel {
            Panel::Removal => {
                card = self.removal_panel(card, cx);
            }
            Panel::Transfers => {
                card = self.limits_panel(card, cx);
            }
            Panel::Updates => {
                let settings = &self.library.updates;
                let toggle = |id: &'static str,
                              action: Act,
                              label: &'static str,
                              hint: &'static str,
                              on: bool| {
                    button(cx, id, action)
                        .debug_selector(move || id.into())
                        .p(px(12.))
                        .rounded(px(12.))
                        .gap(px(12.))
                        .bg(rgb(WHITE))
                        .hover(|s| s.bg(rgb(PALE)))
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(4.))
                                .child(text(label, 14., INK).font_weight(FontWeight::SEMIBOLD))
                                .child(text(hint, 12.5, SUB)),
                        )
                        .child(
                            row()
                                .flex_none()
                                .w(px(34.))
                                .h(px(20.))
                                .px(px(3.))
                                .rounded_full()
                                .bg(rgb(if on { VIOLET } else { 0xb3afc9 }))
                                .when(on, |r| r.justify_end())
                                .child(div().size(px(14.)).rounded_full().bg(rgb(WHITE))),
                        )
                };
                card = card
                    .gap(px(12.))
                    .child(text(format!("Rottent {}  ·  {}",env!("CARGO_PKG_VERSION"),if cfg!(windows) {"Windows x64"} else {"macOS Apple Silicon"}),14.,SUB))
                    .child(toggle("auto-update",Act::AutoUpdate,"Téléchargement automatique","Vérifie GitHub à la connexion, puis toutes les 24 h.", settings.automatic))
                    .child(toggle("install-on-quit",Act::InstallOnQuit,"Installer à la fermeture","Restaure la version précédente si la nouvelle ne démarre pas.",settings.install_on_quit))
                    .when(!self.online() && self.update_archive().is_none(),|d|d.child(text("Connexion requise pour accéder à GitHub.",13.,DEEP)))
                    .when(!self.updates.status.is_empty(), |d|d.child(text(self.updates.status.clone(),14.,DEEP)))
                    .when_some(self.update_archive(),|d,(version,_)|d.child(text(if self.pending_install().is_some(){
                        format!("La version {version} sera installée quand tu quitteras Rottent.")
                    }else if settings.install_on_quit {
                        "Relance la vérification pour autoriser l’installation de cette version.".into()
                    }else{
                        format!("Installation manuelle du ZIP {version} après avoir quitté Rottent.")
                    },13.,SUB)))
                    .child(row().gap(px(8.)).justify_end()
                        .when(self.online() && !self.updates.busy(), |r|r.child(pill(cx,"check-update","refresh",if self.update_archive().is_none(){"Vérifier et télécharger"}else{"Vérifier"},Act::CheckUpdate,self.update_archive().is_none())))
                        .when(self.update_archive().is_some(),|r|r.child(pill(cx,"open-update","folder","Voir le ZIP",Act::RevealUpdate,true))));
            }
            Panel::Storage => {
                card = self.placement_panel(card, cx);
            }
            Panel::Destination => {
                let root = self
                    .pending_destination
                    .as_ref()
                    .unwrap_or(&self.folder.root);
                let changed = root != &self.folder.root;
                let reconnect = self.session_pending_or_connected();
                let path = root.display().to_string();
                card = card
                    .child(text("Les nouveaux téléchargements seront classés dans « En cours » et « Terminés ». Les transferts déjà commencés garderont leur emplacement.", 14., SUB))
                    .child(
                        button(cx, "choose-destination", Act::BrowseDestination)
                            .debug_selector(|| "choose-destination".into())
                            .justify_start().gap(px(12.)).p(px(14.)).bg(rgb(SIDE))
                            .hover(|s| s.bg(rgb(PALE)))
                            .child(icon("folder", 22., DEEP))
                            .child(col().flex_1().min_w_0().gap(px(5.))
                                .child(text("Choisir un dossier…", 15., INK).font_weight(FontWeight::SEMIBOLD))
                                .child(text(path.clone(), 13., SUB).truncate()))
                            .child(icon("chevron-right", 17., SUB))
                            .tooltip(move |w, cx| Tooltip::new(path.clone()).build(w, cx)),
                    )
                    .when(reconnect, |card| card.child(text("La session redémarrera pour appliquer le changement. Les transferts actifs reprendront automatiquement.", 13., DEEP)))
                    .child(row().gap(px(8.))
                        .when(root != &self.folder.default_root, |row| row.child(
                            button(cx, "reset-destination", Act::ResetDestination)
                                .h(px(34.)).px(px(6.)).hover(|s| s.bg(rgb(SIDE)))
                                .child(text("Par défaut", 14., DEEP))))
                        .child(div().flex_1())
                        .when(changed, |row| row.child(pill(cx, "apply-destination", "check",
                            if reconnect { "Appliquer et reconnecter" } else { "Appliquer" }, Act::ApplyDestination, true)))
                        .when(!changed, |row| row.child(pill(cx, "browse-destination", "folder", "Parcourir…", Act::BrowseDestination, true))));
            }
            Panel::Indexer(index) => {
                card = self.source_editor(card, index.is_some(), cx);
            }
            Panel::Add => {
                card = card
                    .child(
                        button(cx, "pick-file", Act::Browse(false))
                            .hover(|s| s.bg(rgb(PALE)))
                            .gap(px(12.))
                            .justify_start()
                            .p(px(16.))
                            .bg(rgb(SIDE))
                            .child(icon("fileadd", 24., DEEP))
                            .child(
                                col()
                                    .flex_1()
                                    .gap(px(4.))
                                    .child(
                                        text("Choisir un fichier .torrent", 15., INK)
                                            .font_weight(FontWeight::SEMIBOLD),
                                    )
                                    .child(text("Ou glisse-le dans la fenêtre", 13., SUB)),
                            )
                            .child(icon("chevron-right", 17., SUB)),
                    )
                    .child(
                        col()
                            .gap(px(8.))
                            .child(text("Lien magnet", 14., INK).font_weight(FontWeight::SEMIBOLD))
                            .child(Input::new(&self.link).cleanable(true)),
                    )
                    .when(!self.online(), |d| {
                        d.child(text(
                            if self.library.direct {
                                "Le téléchargement attendra la reconnexion."
                            } else {
                                "Choisis le VPN ou la connexion directe via le bouclier."
                            },
                            13.,
                            SUB,
                        ))
                    })
                    .child(row().justify_end().child(pill(
                        cx,
                        "submit",
                        "plus",
                        "Ajouter le magnet",
                        Act::AddLink,
                        true,
                    )));
            }
            Panel::ConfirmDirect => {
                card = card
                    .child(text("Tes transferts reprendront sans VPN ni coupe-circuit. Les pairs et les trackers verront ton adresse IP de sortie.", 15., INK))
                    .child(text("Rottent conservera ce choix au prochain démarrage. Tu pourras réactiver le VPN depuis le globe.", 14., SUB))
                    .child(row().justify_between()
                        .child(pill(cx,"cancel-direct","close","Annuler",Act::Show(Panel::Vpn),false)
                            .debug_selector(|| "cancel-direct".into()))
                        .child(pill(cx,"confirm-direct","globe","Utiliser sans VPN",Act::ConfirmDirect,true)
                            .debug_selector(|| "confirm-direct".into())));
            }
            Panel::Vpn if self.library.direct => {
                card = card.child(self.network_selector(cx))
                    .child(row().gap(px(9.)).child(icon("globe", 17., 0x965311))
                        .child(text(if self.online() { "Connexion directe active" } else if self.session_pending_or_connected() { "Connexion directe en cours…" } else { "Connexion directe interrompue" },14.,INK).font_weight(FontWeight::SEMIBOLD)))
                    .child(text("Les pairs et les trackers voient ton adresse IP de sortie. Le coupe-circuit est désactivé.", 14., SUB))
                    .when(self.engine.is_none(), |s| s.child(pill(cx, "direct-retry", "refresh", "Réessayer maintenant", Act::RetryNow, true)));
            }
            Panel::Vpn => {
                card = card.p(px(22.)).gap(px(11.)).child(self.network_selector(cx))
                    .child(text("Le coupe-circuit bloque BitTorrent sans tunnel VPN. Les envois et la lecture S3 passent en HTTPS direct.",14.,SUB));
                if let Some(profile) = &self.profile {
                    let file = self
                        .library
                        .profile
                        .as_deref()
                        .and_then(|p| p.file_name())
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    card = card.child(
                        row()
                            .gap(px(10.))
                            .p(px(13.))
                            .rounded(px(12.))
                            .bg(rgb(SIDE))
                            .child(icon("file", 20., SUB))
                            .child(
                                col()
                                    .gap(px(4.))
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        text(file, 14., INK)
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD),
                                    )
                                    .child(text(profile.endpoint(), 13., SUB).truncate()),
                            )
                            .when(!self.session_pending_or_connected(), |r| {
                                r.child(tool(
                                    cx,
                                    "forget",
                                    "bin",
                                    "Oublier le profil et ses identifiants",
                                    Act::Forget,
                                ))
                            }),
                    );
                    if let Some(seconds) = self.retry_countdown() {
                        card = card
                            .child(text(
                                format!("VPN interrompu. Nouvel essai dans {seconds} s."),
                                14.,
                                INK,
                            ))
                            .child(
                                row()
                                    .justify_between()
                                    .child(pill(
                                        cx,
                                        "disconnect",
                                        "power",
                                        "Annuler",
                                        Act::Disconnect,
                                        false,
                                    ))
                                    .child(pill(
                                        cx,
                                        "retry",
                                        "vpn",
                                        "Réessayer maintenant",
                                        Act::RetryNow,
                                        true,
                                    )),
                            );
                    } else if self.engine.is_some() {
                        card = card.child(pill(
                            cx,
                            "disconnect",
                            "power",
                            if self.online() {
                                "Déconnecter"
                            } else if self.reconnect.is_some() {
                                "Annuler la reconnexion"
                            } else {
                                "Annuler la connexion"
                            },
                            Act::Disconnect,
                            false,
                        ));
                    } else {
                        if let Some(form) = &self.login {
                            let saved = form.saved && !form.edited;
                            card = card
                                .child(Input::new(&form.user).tab_index(1))
                                .child(Input::new(&form.pass).mask_toggle().tab_index(2))
                                .child(
                                    row()
                                        .gap(px(12.))
                                        .child(
                                            text(
                                                if saved {
                                                    "Enregistrés en clair sur cet appareil"
                                                } else {
                                                    "Stockage en clair sur cet appareil"
                                                },
                                                12.5,
                                                SUB,
                                            )
                                            .flex_1(),
                                        )
                                        .when(!saved, |r| {
                                            r.child(
                                                button(cx, "save-login", Act::SaveLogin)
                                                    .debug_selector(|| "save-login".into())
                                                    .child(
                                                        text("Enregistrer", 13., DEEP)
                                                            .font_weight(FontWeight::SEMIBOLD),
                                                    ),
                                            )
                                        })
                                        .when(form.saved, |r| {
                                            r.child(
                                                button(cx, "clear-login", Act::ClearLogin)
                                                    .debug_selector(|| "clear-login".into())
                                                    .child(
                                                        text("Effacer", 13., DEEP)
                                                            .font_weight(FontWeight::SEMIBOLD),
                                                    ),
                                            )
                                        }),
                                );
                        }
                        card = card.child(
                            row()
                                .justify_between()
                                .child(pill(
                                    cx,
                                    "replace",
                                    "folder",
                                    "Changer",
                                    Act::Browse(true),
                                    false,
                                ))
                                .child(pill(
                                    cx,
                                    "connect",
                                    "power",
                                    "Se connecter",
                                    Act::Connect,
                                    true,
                                )),
                        );
                    }
                } else {
                    card = card.child(col().p(px(17.)).bg(rgb(SIDE)).rounded(px(12.)).gap(px(9.))
                        .child(text("Profil .ovpn",15.,INK).font_weight(FontWeight::SEMIBOLD))
                        .child(text("Utilise un profil TUN IPv4 avec certificats intégrés. Le premier serveur du profil sera utilisé.",14.,SUB)))
                        .child(pill(cx,"profile","fileadd","Importer un profil .ovpn",Act::Browse(true),true));
                }
                let auto_connect = self.session_pending_or_connected()
                    || self.login.as_ref().is_some_and(|form| form.saved)
                    || self.profile.as_ref().is_some_and(|p| {
                        !p.auth && self.library.profile_sha256.as_ref() == Some(&p.fingerprint)
                    });
                card = card.child(
                    row()
                        .gap(px(7.))
                        .child(icon("lock", 14., GREEN))
                        .child(text(
                            if auto_connect {
                                "Reconnexion automatique au lancement et en cours de transfert"
                            } else {
                                "OpenVPN intégré · Réseau isolé"
                            },
                            12.5,
                            GREEN,
                        )),
                );
            }
        }
        if self.message.is_some() {
            card = if matches!(panel, Panel::Transfers | Panel::Removal | Panel::Vpn) {
                card.child(
                    div()
                        .id("transfer-error")
                        .debug_selector(|| "transfer-error".into())
                        .w_full()
                        .max_h(px(74.))
                        .overflow_y_scroll()
                        .child(self.alert(cx)),
                )
            } else {
                card.child(self.alert(cx))
            };
        }
        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_center()
            .occlude()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x17142e65))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|desk, _, w, cx| desk.act(Act::Close, w, cx)),
                    ),
            )
            .child(appear(card, ("modal", self.transition), 42.))
    }
}

impl Render for Desk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.drive.player.is_some() {
            return self.video_view(window, cx);
        }
        let view = if self.drive.visible {
            self.drive_view(window, cx)
        } else if self.catalog.visible {
            self.catalog_view(window, cx)
        } else {
            self.library_view(cx)
        };
        let body = appear(view, ("view", self.transition), 21.);
        let main = col()
            .h_full()
            .flex_1()
            .min_w_0()
            .child(self.header(cx))
            .child(div().flex_1().min_h_0().child(body))
            .child(self.footer(cx));
        let frame = row().track_focus(&self.focus);
        #[cfg(target_os = "macos")]
        let frame = frame
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &FullScreen, window, _| window.toggle_fullscreen());
        frame
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(PAPER))
            .text_color(rgb(INK))
            .text_size(px(14.))
            .on_action(cx.listener(|d, _: &Import, w, cx| d.act(Act::Browse(false), w, cx)))
            .on_action(cx.listener(|d, _: &NewLink, w, cx| d.act(Act::Show(Panel::Add), w, cx)))
            .on_action(cx.listener(|d, _: &Find, w, cx| {
                if d.panel.is_none()
                    && !d.drive.visible
                    && !d.catalog.visible
                    && !d.library.items.is_empty()
                {
                    d.act(Act::Search, w, cx)
                }
            }))
            .on_action(cx.listener(|d, _: &Explore, w, cx| {
                if d.panel.is_none() {
                    d.act(Act::Explore, w, cx)
                }
            }))
            .on_action(cx.listener(|d, _: &Configure, w, cx| d.act(Act::Show(Panel::Vpn), w, cx)))
            .on_action(cx.listener(|d, _: &Cancel, w, cx| d.act(Act::Close, w, cx)))
            .on_drop(cx.listener(|d, files: &ExternalPaths, w, cx| d.files(files.paths(), w, cx)))
            .drag_over::<ExternalPaths>(|s, _, _, _| s.border_2().border_color(rgb(VIOLET)))
            .when(
                !self.drive.visible && !self.catalog.visible && self.library.items.is_empty(),
                |d| {
                    d.child(
                        img("art/sky.svg")
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(ObjectFit::Fill),
                    )
                },
            )
            .child(main)
            .when(self.message.is_some() && self.panel.is_none(), |d| {
                d.child(
                    row()
                        .absolute()
                        .bottom(px(64.))
                        .left_0()
                        .right_0()
                        .justify_center()
                        .child(appear(
                            div()
                                .w(px(425.))
                                .rounded(px(15.))
                                .shadow_lg()
                                .child(self.alert(cx)),
                            "notice",
                            8.,
                        )),
                )
            })
            .when_some(self.panel, |d, panel| d.child(self.panel(panel, cx)))
    }
}
