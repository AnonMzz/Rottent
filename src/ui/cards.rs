use super::*;
use crate::{countries, model::Order, protocol::Peer};
use std::collections::BTreeMap;

fn eta(item: &Item) -> String {
    let Some(p) = &item.live else {
        return String::new();
    };
    if item.cloud.is_some() || p.checking || p.download == 0 || p.total <= p.done {
        return String::new();
    }
    format!(
        "  ·  {}",
        remaining((p.total - p.done).div_ceil(p.download))
    )
}

fn remaining(seconds: u64) -> String {
    let time = match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min", seconds / 60),
        3600..86400 => format!("{} h {:02}", seconds / 3600, seconds / 60 % 60),
        _ => format!("{} j {} h", seconds / 86400, seconds / 3600 % 24),
    };
    format!("Fin dans {time}")
}

fn rate(value: Option<u64>) -> String {
    value.map_or_else(|| "—".into(), |v| format!("{}/s", bytes(v)))
}

fn trend(item: &Item) -> impl IntoElement {
    let samples = item.card.history.clone();
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let peak = samples.iter().copied().max().unwrap_or(0).max(1) as f32;
            let mut path = PathBuilder::stroke(px(1.7));
            for (i, speed) in samples.iter().enumerate() {
                let frac = (36 - samples.len() + i) as f32 / 35.;
                let xy = point(
                    bounds.left() + bounds.size.width * frac,
                    bounds.bottom()
                        - px(2.)
                        - (bounds.size.height - px(4.)) * (*speed as f32 / peak),
                );
                if i == 0 {
                    path.move_to(xy);
                } else {
                    path.line_to(xy);
                }
            }
            if let Ok(p) = path.build() {
                w.paint_path(p, rgb(0x937dfa));
            }
        },
    )
    .w(px(90.))
    .h(px(20.))
}

struct Connection<'a> {
    country: &'static str,
    network: Option<countries::Network>,
    peer: &'a Peer,
}

impl Connection<'_> {
    fn operator(&self) -> &'static str {
        self.network
            .map_or("—", |n| if n.name.is_empty() { "Inconnu" } else { n.name })
    }
}

struct Peers<'a> {
    rows: Vec<Connection<'a>>,
    groups: Vec<(&'static str, usize)>,
}

impl<'a> Peers<'a> {
    fn new(item: &'a Item) -> Self {
        let mut groups = BTreeMap::new();
        let mut rows = Vec::new();
        if let Some(p) = &item.live {
            for peer in &p.peers {
                let code = countries::code(peer.address.ip());
                if !matches!(code, countries::PRIVATE | countries::UNKNOWN) {
                    *groups.entry(code).or_insert(0usize) += 1;
                }
                rows.push(Connection {
                    country: code,
                    network: if item.card.expanded {
                        countries::network(peer.address.ip())
                    } else {
                        None
                    },
                    peer,
                });
            }
        }
        let mut groups: Vec<_> = groups.into_iter().collect();
        groups.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        if item.card.expanded {
            rows.sort_by(|left, right| {
                let (a, b) = (left.peer, right.peer);
                let cmp = match item.card.order {
                    Order::Country => {
                        countries::name(left.country).cmp(countries::name(right.country))
                    }
                    Order::Operator => left.operator().cmp(right.operator()),
                    Order::Address => a.address.cmp(&b.address),
                    Order::Received => b.received.cmp(&a.received),
                    Order::Download => b.download.cmp(&a.download),
                    Order::Upload => b.upload.cmp(&a.upload),
                };
                let cmp = if item.card.reverse {
                    cmp.reverse()
                } else {
                    cmp
                };
                cmp.then_with(|| a.address.cmp(&b.address))
            });
        }
        Self { rows, groups }
    }

    fn toggle(&self, index: usize, item: &Item, cx: &Context<Desk>) -> Stateful<Div> {
        let count = self.rows.len();
        let expanded = item.card.expanded;
        let n = self.groups.len();
        let mut title = format!("{count} pair{}", if count > 1 { "s" } else { "" });
        if n > 0 {
            title.push_str(&format!("  ·  {n} pays"));
        }
        button(cx, ("peers", index), Act::Expand(index))
            .debug_selector(|| "peers".into())
            .h(px(31.))
            .gap(px(7.))
            .px(px(9.))
            .rounded(px(8.))
            .when(expanded, |d| d.bg(rgb(SIDE)))
            .hover(|s| s.bg(rgb(PALE)))
            .when(n == 0, |d| d.child(icon("users", 16., DEEP)))
            .children(
                self.groups
                    .iter()
                    .take(3)
                    .map(|(code, _)| text(countries::flag(code), 15., INK)),
            )
            .child(text(title, 13., DEEP).font_weight(FontWeight::SEMIBOLD))
            .child(icon(
                if expanded {
                    "chevron-up"
                } else {
                    "chevron-down"
                },
                14.,
                DEEP,
            ))
    }

    fn table(&self, i: usize, item: &Item, cx: &Context<Desk>) -> Div {
        let mut panel = col()
            .border_t_1()
            .border_color(rgb(LINE))
            .bg(rgb(0xfafaff))
            .px(px(20.))
            .py(px(12.))
            .gap(px(6.));
        if self.rows.is_empty() {
            return panel.child(
                text("Aucun pair connecté pour le moment.", 13., SUB)
                    .debug_selector(|| "no-connected-peer".into())
                    .py(px(8.)),
            );
        }
        if !self.groups.is_empty() {
            let mut labels = self
                .groups
                .iter()
                .take(4)
                .map(|(cc, n)| format!("{} {} ({n})", countries::flag(cc), countries::name(cc)))
                .collect::<Vec<_>>();
            if self.groups.len() > 4 {
                labels.push(format!("+ {} pays", self.groups.len() - 4));
            }
            panel = panel.child(
                text(labels.join("     "), 13., INK)
                    .debug_selector(|| "peer-countries".into())
                    .truncate()
                    .py(px(4.))
                    .font_weight(FontWeight::MEDIUM),
            );
        }
        let mut headings = row().gap(px(8.)).h(px(26.)).flex_none();
        for (key, label, width) in [
            (Order::Country, "Pays estimé", 139.),
            (Order::Address, "IP et port", 158.),
            (Order::Operator, "Opérateur", 0.),
            (Order::Received, "Reçu", 68.),
            (Order::Download, "Débit reçu", 122.),
            (Order::Upload, "Débit envoyé", 105.),
        ] {
            let selected = item.card.order == key;
            let color = if selected { DEEP } else { SUB };
            let is_label = matches!(key, Order::Address | Order::Country | Order::Operator);
            let asc = is_label != item.card.reverse;
            headings = headings.child(
                button(cx, ("sort", i * 8 + key as usize), Act::Sort(i, key))
                    .debug_selector(|| format!("sort-{label}"))
                    .gap(px(3.))
                    .h_full()
                    .rounded(px(5.))
                    .when(width == 0., |s| s.flex_1().min_w_0())
                    .when(width > 0., |s| s.w(px(width)))
                    .when(is_label, |s| s.justify_start())
                    .when(!is_label, |s| s.justify_end())
                    .hover(|s| s.bg(rgb(SIDE)))
                    .child(text(label, 12., color).font_weight(FontWeight::SEMIBOLD))
                    .when(selected, |s| {
                        s.child(icon(
                            if asc { "arrow-up" } else { "arrow-down" },
                            13.,
                            color,
                        ))
                    }),
            );
        }
        let fastest = self
            .rows
            .iter()
            .filter_map(|row| row.peer.download)
            .max()
            .unwrap_or(0)
            .max(1);
        const VISIBLE_ROWS: usize = 4;
        const ROW_HEIGHT: f32 = 36.;
        let rows = col()
            .id(("connections", i))
            .debug_selector(|| "connections".into())
            .overflow_hidden()
            .track_scroll(&item.card.peer_scroll)
            .max_h(px(ROW_HEIGHT * VISIBLE_ROWS as f32))
            .flex_none()
            .children(self.rows.iter().map(|entry| {
                let (cc, p) = (entry.country, entry.peer);
                let key = p.address.to_string();
                let mut operator = text(entry.operator(), 12.5, INK)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .id(SharedString::from(format!("operator-{key}")));
                if let Some(network) = entry.network {
                    let description = format!("{} · AS{}", entry.operator(), network.asn);
                    operator = operator.tooltip(move |window, cx| {
                        Tooltip::new(description.clone()).build(window, cx)
                    });
                }
                let flag = countries::flag(cc);
                let name = countries::name(cc);
                let portion = p.download.unwrap_or(0) as f32 / fastest as f32;
                row()
                    .debug_selector(|| format!("connection-{key}"))
                    .gap(px(8.))
                    .hover(|s| s.bg(rgb(SIDE)))
                    .h(px(ROW_HEIGHT))
                    .flex_none()
                    .border_t_1()
                    .border_color(rgb(0xeeeef7))
                    .child(
                        row()
                            .w(px(139.))
                            .flex_none()
                            .id(SharedString::from(format!("country-{key}")))
                            .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
                            .gap(px(6.))
                            .when(!flag.is_empty(), |r| r.child(text(flag, 15., INK)))
                            .child(text(name, 13., INK).truncate()),
                    )
                    .child(
                        text(key, 12., SUB)
                            .font_family("Menlo")
                            .w(px(158.))
                            .flex_none(),
                    )
                    .child(operator)
                    .child(text(bytes(p.received), 13., SUB).w(px(68.)).text_right())
                    .child(
                        row()
                            .w(px(122.))
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                div()
                                    .w(px(30.))
                                    .h(px(4.))
                                    .rounded_full()
                                    .bg(rgb(LINE))
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(portion))
                                            .rounded_full()
                                            .bg(rgb(VIOLET)),
                                    ),
                            )
                            .child(
                                text(rate(p.download), 13., DEEP)
                                    .min_w(px(76.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_right(),
                            ),
                    )
                    .child(text(rate(p.upload), 13., SUB).w(px(105.)).text_right())
            }));
        let body =
            div()
                .relative()
                .flex_none()
                .child(rows)
                .when(self.rows.len() > VISIBLE_ROWS, |body| {
                    let scroll = item.card.peer_scroll.clone();
                    // Include the peer scrollbar in the local wheel target.
                    body.mr(px(-17.))
                        .pr(px(17.))
                        .on_scroll_wheel(cx.listener(move |desk, event, window, cx| {
                            desk.scroll_list(Some(&scroll), event, window, cx);
                        }))
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .right_0()
                                .w(px(14.))
                                .child(
                                    Scrollbar::vertical(&item.card.peer_scroll)
                                        .id(("peers-scroll", i))
                                        .scrollbar_show(ScrollbarShow::Always),
                                ),
                        )
                });
        panel.child(headings).child(body)
    }
}

impl Desk {
    pub(super) fn item(&self, i: usize, item: &Item, cx: &Context<Self>) -> Div {
        let live = item.live.as_ref();
        let videos = item.videos.as_deref().unwrap_or_default();
        let playable = item.finished && !videos.is_empty();
        let cloud_only = item.finished && item.cloud.as_ref().is_some_and(|t| !t.local);
        let copying = self.drive.copying(&item.id);
        let queued = self.queued(item);
        let active = item.active() && self.online() && !queued;
        let peers = Peers::new(item);
        let checking = live.is_some_and(|p| p.checking);
        let ratio = item.ratio();
        let color = if item.finished {
            GREEN
        } else if item.failure.is_some() {
            0x9a3535
        } else if active {
            VIOLET
        } else {
            SUB
        };
        let glyph = if item.finished {
            "done"
        } else if item.failure.is_some() {
            "alert"
        } else if item.paused {
            "pause"
        } else if queued {
            "loader-circle"
        } else if !active {
            "lock"
        } else {
            "download"
        };
        let status = if item.finished {
            "Terminé"
        } else if let Some(reason) = item.failure {
            reason.label()
        } else if item.paused {
            "En pause"
        } else if queued {
            "En file d’attente"
        } else if !active {
            if self.library.direct {
                "En attente de connexion"
            } else {
                "En attente du VPN"
            }
        } else if let Some(t) = &item.cloud
            && let Some(p) = live
        {
            if t.confirmed == p.total && p.total > 0 {
                "Finalisation S3…"
            } else if p.done == p.total && p.total > 0 {
                "Envoi vers S3"
            } else if item.card.buffer_full {
                "Tampon plein · Envoi en cours"
            } else if p.peers.is_empty() && p.download == 0 && p.upload == 0 {
                "Recherche de pairs…"
            } else {
                "Transfert en cours"
            }
        } else if checking {
            "Vérification…"
        } else if live.is_none() {
            "Recherche des métadonnées…"
        } else if peers.rows.is_empty() {
            "Recherche de pairs…"
        } else {
            "Téléchargement"
        };
        let mut subtitle = status.to_owned();
        if let Some(t) = &item.cloud {
            subtitle.push_str(if t.local {
                "  ·  S3 + disque"
            } else {
                "  ·  S3"
            });
            if t.encrypted {
                subtitle.push_str(" (AES)");
            }
        }
        if item.total > 0 {
            let amount = if item.finished {
                bytes(item.total)
            } else {
                format!("{} sur {}", bytes(item.done), bytes(item.total))
            };
            subtitle.push_str(&format!("  ·  {amount}{}", eta(item)));
            if active && item.cloud.is_some() && live.is_some() {
                subtitle.push_str(" reçus");
            }
        }
        if (!active || item.finished)
            && let Some(t) = &item.cloud
        {
            subtitle.push_str(&format!("  ·  {}", self.drive.label(t)));
        }
        if copying {
            subtitle.clone_from(&self.drive.status);
        }
        let heading = row()
            .gap(px(13.))
            .child(
                row()
                    .size(px(40.))
                    .flex_none()
                    .justify_center()
                    .rounded(px(12.))
                    .bg(rgb(if item.finished {
                        MINT
                    } else if active {
                        PALE
                    } else {
                        SIDE
                    }))
                    .child(icon(glyph, 20., color)),
            )
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(3.))
                    .child(
                        text(item.name.clone(), 16., INK)
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate(),
                    )
                    .child(
                        text(
                            subtitle,
                            13.,
                            if item.failure.is_some() { color } else { SUB },
                        )
                        .truncate(),
                    ),
            )
            .when(playable, |d| {
                let multiple = videos.len() > 1;
                let label = if multiple {
                    format!("{} vidéos", videos.len())
                } else {
                    "Lire".to_owned()
                };
                let action = if multiple {
                    Act::Expand(i)
                } else {
                    Act::PlayLocal(i, 0)
                };
                d.child(
                    button(cx, ("local-video", i), action)
                        .debug_selector(move || format!("local-video-{i}"))
                        .h(px(36.))
                        .px(px(15.))
                        .gap(px(7.))
                        .rounded_full()
                        .bg(rgb(VIOLET))
                        .hover(|s| s.bg(rgb(0x5333e8)))
                        .child(icon("video-play", 15., WHITE))
                        .child(text(label, 14., WHITE).font_weight(FontWeight::SEMIBOLD))
                        .when(multiple, |b| {
                            b.child(icon(
                                if item.card.expanded {
                                    "chevron-up"
                                } else {
                                    "chevron-down"
                                },
                                15.,
                                WHITE,
                            ))
                        }),
                )
            })
            .when(cloud_only, |d| {
                let action = if copying {
                    cloud::Action::Cancel
                } else {
                    cloud::Action::Copy(i)
                };
                d.child(
                    copy_button(cx, ("copy-local", i), action)
                        .debug_selector(move || format!("copy-local-{i}")),
                )
            })
            .when(!cloud_only && !playable && item.total > 0, |d| {
                let pct = if item.finished {
                    "100 %".to_string()
                } else if item.done > 0 && ratio < 0.001 {
                    "< 0,1 %".to_string()
                } else {
                    format!("{:.1} %", (ratio * 100.).min(99.9)).replace('.', ",")
                };
                d.child(text(pct, 19., color).font_weight(FontWeight::SEMIBOLD))
            })
            .child(div().w(px(1.)).h(px(25.)).bg(rgb(LINE)))
            .child(
                row()
                    .gap(px(3.))
                    .when(!item.finished, |r| {
                        r.child(tool(
                            cx,
                            ("toggle", i),
                            if item.paused { "play" } else { "pause" },
                            if item.paused {
                                "Reprendre"
                            } else {
                                "Mettre en pause"
                            },
                            Act::Toggle(i),
                        ))
                    })
                    .when(item.cloud.is_some(), |r| {
                        r.child(tool(
                            cx,
                            ("open-s3", i),
                            "cloud",
                            "Voir dans le bucket",
                            Act::Cloud(cloud::Action::Browse(i)),
                        ))
                    })
                    .when(item.cloud.as_ref().is_none_or(|t| t.local), |r| {
                        r.child(tool(
                            cx,
                            ("open", i),
                            "folder-open",
                            if cfg!(windows) {
                                "Voir dans l’explorateur"
                            } else {
                                "Voir dans le Finder"
                            },
                            Act::Open(Some(i)),
                        ))
                    })
                    .child(tool(
                        cx,
                        ("remove", i),
                        "bin",
                        "Retirer le torrent ou supprimer ses fichiers",
                        Act::Remove(i),
                    )),
            );
        let bar = div()
            .h_full()
            .rounded_full()
            .bg(rgb(color))
            .when(item.done > 0, |b| b.min_w(px(3.)));
        let fill = if active && (live.is_none() || checking) {
            bar.w(relative(0.22))
                .with_animation(
                    ("scan", i),
                    Animation::new(Duration::from_millis(1500)).repeat(),
                    |d, t| {
                        d.relative()
                            .left(relative(0.39 - 0.39 * (t * std::f32::consts::TAU).cos()))
                    },
                )
                .into_any_element()
        } else if active && ratio > item.card.previous_ratio {
            let from = item.card.previous_ratio;
            bar.with_animation(
                SharedString::from(format!("{}-{}", item.id, item.done)),
                Animation::new(Duration::from_millis(520)),
                move |d, t| d.w(relative(from + (ratio - from) * (1. - (1. - t).powi(2)))),
            )
            .into_any_element()
        } else {
            bar.w(relative(ratio)).into_any_element()
        };
        let content = col()
            .px(px(20.))
            .pt(px(18.))
            .pb(px(if active { 12. } else { 18. }))
            .gap(px(13.))
            .child(heading)
            .when(!item.finished, |d| {
                d.child(
                    div()
                        .h(px(7.))
                        .w_full()
                        .rounded_full()
                        .bg(rgb(0xebe9f7))
                        .overflow_hidden()
                        .child(fill),
                )
            })
            .when_some(item.cloud.as_ref().filter(|_| active), |d, t| {
                let info = self.drive.label(t).to_owned();
                d.child(
                    row()
                        .gap(px(6.))
                        .child(icon("arrow-down", 17., VIOLET))
                        .child(text("Torrent", 13., SUB))
                        .child(
                            text(rate(live.map(|p| p.download)), 14., DEEP)
                                .font_weight(FontWeight::SEMIBOLD)
                                .flex_none()
                                .debug_selector(|| "s3-receive-rate".into()),
                        )
                        .child(div().w(px(10.)))
                        .child(icon("arrow-up", 17., GREEN))
                        .child(text("S3 direct", 13., SUB))
                        .child(
                            text(rate(live.map(|p| p.upload)), 14., GREEN)
                                .font_weight(FontWeight::SEMIBOLD)
                                .flex_none()
                                .debug_selector(|| "s3-upload-rate".into()),
                        )
                        .child(div().flex_1())
                        .child(icon("cloud", 16., DEEP))
                        .child(text(info, 13., DEEP).truncate().min_w_0())
                        .when(self.drive.uploading(&item.id), |r| {
                            let time = match item.card.eta_seconds {
                                Some(seconds) => remaining(seconds),
                                None if item.total > 0 && item.done == item.total => {
                                    "Finalisation…".into()
                                }
                                None => "Estimation…".into(),
                            };
                            r.child(
                                text(format!("· {time}"), 13., DEEP)
                                    .flex_none()
                                    .debug_selector(|| "s3-eta".into()),
                            )
                            .child(div().mx(px(3.)).w(px(1.)).h(px(16.)).bg(rgb(LINE)))
                            .child(peers.toggle(i, item, cx))
                        }),
                )
            })
            .when(active && item.cloud.is_none(), |d| {
                d.child(
                    row()
                        .gap(px(7.))
                        .child(icon("arrow-down", 17., VIOLET))
                        .child(
                            text(rate(live.map(|p| p.download)), 14., DEEP)
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .when(item.card.history.len() >= 2, |r| r.child(trend(item)))
                        .child(div().w(px(9.)))
                        .child(icon("arrow-up", 16., SUB))
                        .child(text(rate(live.map(|p| p.upload)), 13., SUB))
                        .child(div().flex_1())
                        .child(peers.toggle(i, item, cx)),
                )
            });
        col()
            .flex_none()
            .overflow_hidden()
            .bg(rgb(WHITE))
            .rounded(px(16.))
            .border_1()
            .border_color(rgb(if item.card.expanded { 0xc8bcff } else { LINE }))
            .child(content)
            .when(
                item.finished && item.card.expanded && videos.len() > 1,
                |d| {
                    let list = col()
                        .id(("local-files", i))
                        .max_h(px(216.))
                        .overflow_y_scroll()
                        .p(px(8.))
                        .border_t_1()
                        .border_color(rgb(LINE));
                    d.child(list.children(videos.iter().enumerate().map(|(n, path)| {
                        let name = path
                            .file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_string();
                        let format = path
                            .extension()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_ascii_uppercase();
                        let folder = path.parent().and_then(|d| d.file_name());
                        let original = path.display().to_string();
                        button(cx, ("local-file", n), Act::PlayLocal(i, n))
                            .debug_selector(move || format!("file-{i}-{n}"))
                            .group("episode")
                            .justify_start()
                            .gap(px(12.))
                            .h(px(44.))
                            .px(px(12.))
                            .hover(|s| s.bg(rgb(0xf5f3ff)))
                            .child(
                                row()
                                    .size(px(26.))
                                    .rounded_full()
                                    .justify_center()
                                    .flex_none()
                                    .bg(rgb(0xf1edff))
                                    .group_hover("episode", |s| s.bg(rgb(PALE)))
                                    .child(icon("video-play", 13., DEEP)),
                            )
                            .child(text(name, 14., INK).flex_1().min_w_0().truncate())
                            .when_some(folder, |b, dir| {
                                b.child(
                                    text(dir.to_string_lossy().to_string(), 12., SUB)
                                        .max_w(px(140.))
                                        .truncate(),
                                )
                            })
                            .child(
                                text(format, 11., SUB)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .bg(rgb(SIDE))
                                    .px(px(7.))
                                    .py(px(3.))
                                    .rounded(px(6.)),
                            )
                            .tooltip(move |window, cx| {
                                Tooltip::new(original.clone()).build(window, cx)
                            })
                    })))
                },
            )
            .when(active && item.card.expanded, |d| {
                d.child(appear(peers.table(i, item, cx), ("expanded", i), -14.))
            })
    }
}
