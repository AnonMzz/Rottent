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
    fn accepts(self, item: &Item, online_or_reconnecting: bool) -> bool {
        match self {
            Self::All => true,
            Self::Running => item.active() && online_or_reconnecting,
            Self::Paused => item.paused,
            Self::Done => item.finished,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::All => "Tous",
            Self::Running => "En cours",
            Self::Paused => "En pause",
            Self::Done => "Terminés",
        }
    }
}

impl Desk {
    fn retry_countdown(&self) -> Option<u64> {
        self.reconnect
            .as_ref()
            .filter(|_| self.engine.is_none())
            .map(|r| r.remaining_secs)
    }

    fn header(&self, cx: &Context<Self>) -> Div {
        let pending = self.session_pending_or_connected() && !self.online();
        let online = self.online();
        let label: SharedString = if let Some(seconds) = self.retry_countdown() {
            format!("Reconnexion dans {seconds} s").into()
        } else if self.reconnect.is_some() {
            "Reconnexion…".into()
        } else if pending {
            "Connexion…".into()
        } else if online {
            "VPN connecté".into()
        } else if self.profile.is_some() {
            "VPN déconnecté".into()
        } else {
            "Configurer le VPN".into()
        };
        let badge = if pending {
            icon("loader-circle", 19., VIOLET)
                .with_animation(
                    "spinner",
                    Animation::new(Duration::from_millis(1200)).repeat(),
                    |s, t| s.with_transformation(Transformation::rotate(percentage(t))),
                )
                .into_any_element()
        } else {
            icon(
                if online { "shield" } else { "vpn" },
                19.,
                if online { GREEN } else { INK },
            )
            .into_any_element()
        };
        let vpn = button(cx, "vpn", Act::Show(Panel::Vpn))
            .debug_selector(|| "vpn".into())
            .gap(px(8.))
            .h(px(36.))
            .px(px(11.))
            .rounded_full()
            .hover(|s| s.bg(rgb(SIDE)))
            .child(badge)
            .child(
                text(label, 14., if online { GREEN } else { INK }).font_weight(FontWeight::MEDIUM),
            )
            .child(icon("chevron-down", 14., SUB));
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
                let title = if self.drive.visible
                    && self.drive.form.is_some()
                    && self.drive.config.is_some()
                {
                    "Mon bucket"
                } else {
                    "Bibliothèque"
                };
                r.child(
                    button(cx, "back-library", back)
                        .debug_selector(|| "arrow-left".into())
                        .h(px(36.))
                        .gap(px(8.))
                        .px(px(9.))
                        .hover(|s| s.bg(rgb(SIDE)))
                        .child(icon("arrow-left", 19., DEEP))
                        .child(text(title, 15., DEEP).font_weight(FontWeight::SEMIBOLD)),
                )
            })
            .child(div().flex_1())
            .when(!self.drive.visible, |r| {
                r.child(
                    button(cx, "cloud", Act::Cloud(cloud::Action::Open))
                        .debug_selector(|| "s3".into())
                        .gap(px(7.))
                        .h(px(35.))
                        .px(px(11.))
                        .rounded_full()
                        .when(self.drive.config.is_some(), |s| s.bg(rgb(PALE)))
                        .hover(|s| s.bg(rgb(SIDE)))
                        .child(icon("cloud", 18., DEEP))
                        .child(
                            text(
                                if self.drive.config.is_some() {
                                    "Mon S3"
                                } else {
                                    "S3 / R2"
                                },
                                13.,
                                DEEP,
                            )
                            .font_weight(FontWeight::SEMIBOLD),
                        )
                        .tooltip(|w, cx| Tooltip::new("Stockage S3 et Cloudflare R2").build(w, cx)),
                )
            })
            .child(vpn)
            .when(!self.drive.visible && !self.catalog.visible, |r| {
                r.child(
                    pill(cx, "explore", "search", "Rechercher", Act::Explore, false)
                        .debug_selector(|| "explore".into())
                        .tooltip(|w, cx| {
                            Tooltip::new(if cfg!(windows) {
                                "Chercher des torrents  Ctrl+K"
                            } else {
                                "Chercher des torrents  ⌘K"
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
        for (i, filter) in [Filter::All, Filter::Running, Filter::Paused, Filter::Done]
            .into_iter()
            .enumerate()
        {
            let count = self
                .library
                .items
                .iter()
                .filter(|item| filter.accepts(item, self.online() || self.reconnect.is_some()))
                .count();
            let active = self.filter == filter;
            let col = if active { VIOLET } else { SUB };
            let tab = button(cx, ("filter", i), Act::Filter(filter))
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
                            if self.search { "close" } else { "search" },
                            if cfg!(windows) {
                                "Filtrer la bibliothèque  Ctrl+F"
                            } else {
                                "Filtrer la bibliothèque  ⌘F"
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
        let mut down = 0;
        let mut up = 0;
        for live in self.library.items.iter().filter_map(|i| i.live.as_ref()) {
            down += live.download;
            up += live.upload;
        }
        row()
            .h(px(52.))
            .flex_none()
            .px(px(25.))
            .gap(px(7.))
            .bg(rgba(0xffffffbd))
            .border_t_1()
            .border_color(rgba(0x41388612))
            .child(icon("lock", 15., DEEP))
            .child(text("Kill switch actif", 13., DEEP).font_weight(FontWeight::MEDIUM))
            .child(div().flex_1())
            .child(icon("arrow-down", 16., VIOLET))
            .child(text(format!("{}/s", bytes(down)), 13., SUB))
            .child(div().w(px(9.)))
            .child(icon("arrow-up", 16., DEEP))
            .child(text(format!("{}/s", bytes(up)), 13., SUB))
            .child(div().mx(px(10.)).w(px(1.)).h(px(17.)).bg(rgb(LINE)))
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
        col()
            .size_full()
            .justify_center()
            .items_center()
            .pb(px(57.))
            .child(self.cat.clone())
            .child(text("On télécharge quoi ?", 30., INK).font_weight(FontWeight::BOLD))
            .child(
                text(
                    "Glisse un fichier .torrent ici ou ajoute un lien magnet.",
                    15.,
                    SUB,
                )
                .mt(px(7.)),
            )
            .child(row().mt(px(23.)).gap(px(12.)).child(file).child(link))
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

    fn library_view(&self, cx: &Context<Self>) -> Div {
        let query = if self.search {
            self.query.read(cx).value().to_lowercase()
        } else {
            String::new()
        };
        let items: Vec<_> = self
            .library
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| {
                self.filter
                    .accepts(i, self.online() || self.reconnect.is_some())
                    && (query.is_empty() || i.name.to_lowercase().contains(&query))
            })
            .collect();
        if self.library.items.is_empty() {
            return self.empty(cx);
        }
        let active = self.library.items.iter().any(Item::active);
        let (title, hint) = if self.reconnect.is_some() {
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
                "Connecte le VPN pour lancer les transferts.",
            )
        } else if active {
            (
                "Transferts en cours",
                "Les données transitent par le tunnel OpenVPN.",
            )
        } else if self.library.items.iter().any(|i| i.failed) {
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
        let banner = row()
            .w_full()
            .flex_none()
            .gap(px(15.))
            .pb(px(12.))
            .child(self.cat.clone())
            .child(
                col()
                    .flex_1()
                    .gap(px(5.))
                    .child(text(title, 18., INK).font_weight(FontWeight::SEMIBOLD))
                    .child(text(hint, 13., SUB)),
            );
        let list = col()
            .id("list")
            .gap(px(14.))
            .size_full()
            .overflow_hidden()
            .track_scroll(&self.library_scroll)
            .pb(px(16.))
            .when(items.is_empty(), |d| {
                d.child(
                    text("Aucun torrent dans cette vue.", 15., SUB)
                        .mt(px(42.))
                        .text_center(),
                )
            })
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
            .gap(px(9.))
            .px(px(12.))
            .py(px(8.))
            .bg(rgb(0xffedec))
            .rounded(px(11.))
            .flex_none()
            .child(icon("alert", 18., DEEP))
            .child(text(self.message.clone().unwrap_or_default(), 13., 0x9a3535).flex_1())
            .child(tool(cx, "dismiss", "close", "Fermer", Act::Dismiss).size(px(24.)))
    }

    fn panel(&self, panel: Panel, cx: &Context<Self>) -> Div {
        let (heading, glyph) = match panel {
            Panel::Storage => ("Où enregistrer le torrent ?", "download"),
            Panel::Destination => ("Dossier de destination", "folder"),
            Panel::Indexer(None) => ("Ajouter une source", "globe"),
            Panel::Indexer(Some(_)) => ("Modifier la source", "settings-2"),
            Panel::Add => ("Ajouter un torrent", "magnet"),
            Panel::Vpn => ("Connexion OpenVPN", "shield"),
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
                    .child(tool(cx, "close", "close", "Fermer", Act::Close)),
            );
        match panel {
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
                    .when(reconnect, |card| card.child(text("Le VPN se reconnectera pour appliquer le changement. Les transferts actifs reprendront automatiquement.", 13., DEEP)))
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
                            "Le téléchargement attendra la connexion au VPN.",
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
            Panel::Vpn => {
                card = card.child(text("Le kill switch bloque les transferts de Rottent tant que le tunnel VPN est indisponible.",14.,SUB));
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
            card = card.child(self.alert(cx));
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
        let view = if self.drive.visible {
            self.drive_view(cx)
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
            .when(self.message.is_some() && self.panel.is_none(), |d| {
                d.child(div().mx(px(32.)).mb(px(8.)).child(self.alert(cx)))
            })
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
            .when_some(self.panel, |d, panel| d.child(self.panel(panel, cx)))
    }
}
