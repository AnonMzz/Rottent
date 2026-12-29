use super::*;
use crate::search::{Kind, MAX_SOURCES};

impl Desk {
    pub(super) fn source_editor(&self, card: Div, editing: bool, cx: &Context<Self>) -> Div {
        let Some(form) = &self.catalog.editor else {
            return card;
        };
        let mut kinds = row().gap(px(6.)).p(px(4.)).bg(rgb(SIDE)).rounded(px(11.));
        for (i, kind) in [Kind::Torznab, Kind::Rss].into_iter().enumerate() {
            let selected = kind == form.kind;
            kinds = kinds.child(
                button(cx, ("kind", i), Act::SetKind(kind))
                    .debug_selector(move || kind.label().to_string())
                    .flex_1()
                    .h(px(32.))
                    .when(selected, |b| b.bg(rgb(WHITE)).shadow_xs())
                    .hover(|b| b.bg(rgb(PALE)))
                    .child(
                        text(kind.label(), 14., if selected { DEEP } else { SUB })
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
            );
        }
        let torznab = form.kind == Kind::Torznab;
        card.child(kinds)
            .child(text(if torznab {
                "Colle l’URL Torznab complète fournie par ton indexeur, Jackett ou Prowlarr."
            } else {
                "Colle le lien du flux RSS. Rottent filtrera les titres sur cet appareil."
            }, 13., SUB))
            .child(Input::new(&form.name).tab_index(1))
            .child(Input::new(&form.endpoint).mask_toggle().tab_index(2))
            .when(torznab, |d| d.child(Input::new(&form.key).mask_toggle().tab_index(3)))
            .child(col().gap(px(5.))
                .child(text(if self.library.direct { "Les sources distantes utilisent ta connexion directe en HTTPS." } else { "Localhost et IP privées en direct. HTTPS via le VPN pour les autres sources." }, 13., SUB))
                .child(text("URL et clé enregistrées en clair sur cet appareil.", 12.5, SUB)))
            .child(row().gap(px(10.))
                .when(editing, |r| r.child(button(cx, "delete-source", Act::DeleteSource)
                    .debug_selector(|| "delete-source".into())
                    .h(px(34.)).px(px(10.)).gap(px(6.)).hover(|s| s.bg(rgb(0xffedec)))
                    .child(icon("bin", 16., 0x9a3535)).child(text("Supprimer", 13., 0x9a3535))))
                .child(div().flex_1())
                .child(pill(cx,"save-source","check","Enregistrer",Act::SaveSource,true)
                    .debug_selector(|| "save-source".into())))
    }

    fn sources(&self, cx: &Context<Self>) -> Div {
        let c = &self.catalog;
        let mut sources = col()
            .id("sources")
            .overflow_y_scroll()
            .min_h_0()
            .gap(px(5.))
            .child(
                button(cx, "all-sources", Act::SelectSource(None))
                    .h(px(40.))
                    .px(px(11.))
                    .justify_start()
                    .gap(px(8.))
                    .when(c.selected.is_none(), |s| s.bg(rgb(PALE)))
                    .hover(|b| b.bg(rgb(SIDE)))
                    .child(icon("globe", 16., DEEP))
                    .child(text("Toutes les sources", 13., DEEP).font_weight(FontWeight::SEMIBOLD)),
            );
        for (i, source) in c.sources.iter().enumerate() {
            let selected = c.selected == Some(i);
            let mode = if source.local() {
                "Local"
            } else if self.library.direct {
                "Direct"
            } else {
                "VPN"
            };
            sources = sources.child(
                row()
                    .h(px(57.))
                    .flex_none()
                    .rounded(px(10.))
                    .when(selected, |s| s.bg(rgb(PALE)))
                    .hover(|s| s.bg(rgb(SIDE)))
                    .child(
                        button(cx, ("source", i), Act::SelectSource(Some(i)))
                            .debug_selector(move || format!("source-{i}"))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .pl(px(11.))
                            .justify_start()
                            .child(
                                col()
                                    .min_w_0()
                                    .flex_1()
                                    .gap(px(3.))
                                    .child(
                                        text(source.name.clone(), 14., INK)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .truncate(),
                                    )
                                    .child(text(
                                        format!("{} · {mode}", source.kind.label()),
                                        12.,
                                        SUB,
                                    )),
                            ),
                    )
                    .child(tool(
                        cx,
                        ("edit-source", i),
                        "settings-2",
                        "Modifier la source",
                        Act::Show(Panel::Indexer(Some(i))),
                    )),
            );
        }
        col()
            .w(px(208.))
            .flex_none()
            .gap(px(13.))
            .pr(px(16.))
            .border_r_1()
            .border_color(rgb(LINE))
            .child(text("Sources", 18., INK).font_weight(FontWeight::BOLD))
            .child(sources)
            .when(c.sources.len() < MAX_SOURCES, |d| {
                d.child(
                    button(cx, "new-source", Act::Show(Panel::Indexer(None)))
                        .debug_selector(|| "new-source".into())
                        .gap(px(7.))
                        .h(px(38.))
                        .bg(rgb(WHITE))
                        .border_1()
                        .border_color(rgb(LINE))
                        .hover(|b| b.bg(rgb(PALE)))
                        .child(icon("plus", 16., DEEP))
                        .child(
                            text("Ajouter une source", 13., DEEP).font_weight(FontWeight::SEMIBOLD),
                        ),
                )
            })
    }

    fn hit(&self, i: usize, cx: &Context<Self>) -> Div {
        let c = &self.catalog;
        let hit = &c.hits[i];
        let title = hit.title.clone();
        let kind = if hit.link.scheme() == "magnet" {
            "Magnet"
        } else {
            ".torrent"
        };
        let mut details = format!("{} · {kind}", c.sources[hit.source].name);
        if let Some(size) = hit.size {
            details.push_str(&format!(" · {}", bytes(size)));
        }
        let mut result = row()
            .gap(px(12.))
            .h(px(70.))
            .flex_none()
            .px(px(15.))
            .rounded(px(13.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(LINE))
            .child(
                col()
                    .gap(px(4.))
                    .flex_1()
                    .min_w_0()
                    .child(
                        text(title.clone(), 14., INK)
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .id(("hit-title", i))
                            .tooltip(move |w, cx| Tooltip::new(title.clone()).build(w, cx)),
                    )
                    .child(text(details, 12.5, SUB).truncate()),
            );
        for (name, hint, value, color) in [
            ("arrow-up", "Seeders", hit.seeds, GREEN),
            ("arrow-down", "Leechers", hit.leeches, SUB),
        ] {
            result = result.child(
                row()
                    .id((name, i))
                    .w(px(62.))
                    .flex_none()
                    .gap(px(4.))
                    .tooltip(move |w, cx| Tooltip::new(hint).build(w, cx))
                    .child(icon(name, 14., color))
                    .child(
                        text(
                            value.map_or_else(|| "—".into(), |n| n.to_string()),
                            13.,
                            color,
                        )
                        .truncate(),
                    ),
            );
        }
        result.child(self.hit_action(i, cx))
    }

    pub(super) fn hit_action(&self, i: usize, cx: &Context<Self>) -> Div {
        let c = &self.catalog;
        let hit = &c.hits[i];
        let known = hit
            .hash
            .as_ref()
            .is_some_and(|hash| self.library.items.iter().any(|item| &item.id == hash));
        if known {
            row()
                .justify_center()
                .w(px(90.))
                .gap(px(5.))
                .child(icon("check", 16., GREEN))
                .child(text("Ajouté", 13., GREEN))
        } else if !c.jobs.is_empty() {
            row().justify_center().w(px(90.)).child(text(
                if c.adding == Some(i) {
                    "Ajout…"
                } else {
                    "…"
                },
                13.,
                SUB,
            ))
        } else {
            row().child(
                button(cx, ("add-hit", i), Act::AddHit(i))
                    .debug_selector(move || format!("add-hit-{i}"))
                    .w(px(90.))
                    .h(px(33.))
                    .rounded_full()
                    .bg(rgb(PALE))
                    .gap(px(5.))
                    .hover(|s| s.bg(rgb(0xdcd5ff)))
                    .child(icon("plus", 15., DEEP))
                    .child(text("Ajouter", 13., DEEP).font_weight(FontWeight::SEMIBOLD)),
            )
        }
    }

    pub(super) fn catalog_view(&self, window: &Window, cx: &Context<Self>) -> Div {
        let c = &self.catalog;
        if c.sources.is_empty() {
            return col().size_full().justify_center().items_center().gap(px(12.)).pb(px(50.))
                .child(moka::view(&self.cat, 0.58))
                .child(text("Trouver des torrents", 25., INK).font_weight(FontWeight::BOLD))
                .when(c.load_failed, |d| d.child(text("Impossible de lire indexers.json. Vérifie le fichier et ses permissions puis relance Rottent.", 14., 0x9a3535)))
                .when(!c.load_failed, |d| d.child(text("Ajoute un indexeur Torznab ou un flux RSS pour lancer ta première recherche.", 15., SUB))
                    .child(row().mt(px(10.)).child(pill(cx, "first-source", "plus", "Ajouter une source", Act::Show(Panel::Indexer(None)), true)
                        .debug_selector(|| "new-source".into()))));
        }
        let busy = !c.jobs.is_empty();
        let searching = busy && c.adding.is_none();
        let can_search =
            !busy || (searching && c.submitted.as_deref() != Some(c.query.read(cx).value().trim()));
        let heading = match &c.submitted {
            Some(q) if searching && q.is_empty() => "Nouveautés".into(),
            _ if searching => "Recherche en cours…".to_string(),
            Some(query) => {
                let n = c.hits.len();
                let suffix = if query.is_empty() {
                    " · Nouveautés".into()
                } else {
                    format!(" pour « {query} »")
                };
                format!("{n} résultat{}{suffix}", if n > 1 { "s" } else { "" })
            }
            None => "Recherche de torrents".into(),
        };
        let available = f32::from(window.viewport_size().width) - (64. + 208. + 22. + 11.);
        let columns = if c.grid {
            ((available + 14.) / 172.).floor().max(1.) as usize
        } else {
            1
        };
        let width = ((available + 14.) / columns as f32 - 14.).floor();
        let height = (width * 1.5).clamp(170., 304.);
        let count = c.hits.len().div_ceil(columns);
        let results = if count == 0 && searching {
            gallery::loading(c.grid, columns, width, height)
        } else if count == 0 {
            let hint = if !c.errors.is_empty() {
                "Aucun résultat disponible."
            } else if c.submitted.is_none() {
                "Saisis quelques mots ou lance une recherche vide pour voir les nouveautés."
            } else {
                "Essaie d’autres mots-clés ou sélectionne une autre source."
            };
            col()
                .size_full()
                .items_center()
                .justify_center()
                .gap(px(14.))
                .child(moka::view(&self.cat, 0.45))
                .child(text(hint, 14., SUB).max_w(px(365.)).text_center())
        } else {
            // Only build the visible rows, even while the transfer stats refresh.
            let list = uniform_list(
                "search-results",
                count,
                cx.processor(move |desk, range: std::ops::Range<usize>, _, cx| {
                    desk.catalog.posters.begin_frame();
                    range
                        .map(|index| {
                            let (content, row_height) = if desk.catalog.grid {
                                (
                                    desk.poster_row(index * columns, columns, width, height, cx),
                                    height + 109.,
                                )
                            } else {
                                (desk.hit(index, cx), 78.)
                            };
                            div().h(px(row_height)).pr(px(11.)).child(content)
                        })
                        .collect()
                }),
            )
            .size_full()
            .track_scroll(c.scroll.clone());
            div().size_full().relative().child(list).child(
                div()
                    .absolute()
                    .right(px(-5.))
                    .top_0()
                    .bottom_0()
                    .w(px(13.))
                    .child(Scrollbar::vertical(&c.scroll).id("results-scroll")),
            )
        };
        let pane = col()
            .flex_1()
            .min_w_0()
            .gap(px(16.))
            .child(
                row()
                    .gap(px(10.))
                    .pr(px(11.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&c.query).cleanable(true)),
                    )
                    .when(can_search, |d| {
                        d.child(
                            pill(cx, "lookup", "search", "Rechercher", Act::Lookup, true)
                                .debug_selector(|| "lookup".into()),
                        )
                    })
                    .when(!can_search, |d| {
                        d.child(pill(
                            cx,
                            "cancel-lookup",
                            "close",
                            "Annuler",
                            Act::CancelLookup,
                            false,
                        ))
                    }),
            )
            .child(
                row()
                    .gap(px(10.))
                    .pr(px(11.))
                    .child(
                        text(heading, 16., INK)
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .when(searching, |r| {
                        r.child(icon("loader-circle", 17., VIOLET).with_animation(
                            "search-spinner",
                            Animation::new(Duration::from_millis(1000)).repeat(),
                            |s, t| s.with_transformation(Transformation::rotate(percentage(t))),
                        ))
                    })
                    .child(gallery::controls(c.grid, cx)),
            )
            .when(!c.errors.is_empty(), |d| {
                d.child(
                    col()
                        .id("source-errors")
                        .max_h(px(92.))
                        .overflow_y_scroll()
                        .rounded(px(9.))
                        .bg(rgb(0xffedec))
                        .px(px(12.))
                        .py(px(8.))
                        .gap(px(4.))
                        .children(
                            c.errors
                                .iter()
                                .map(|message| text(message.clone(), 13., 0x9a3535)),
                        ),
                )
            })
            .child(div().flex_1().min_h_0().child(results));
        div()
            .flex()
            .flex_row()
            .size_full()
            .px(px(32.))
            .py(px(21.))
            .gap(px(22.))
            .child(self.sources(cx))
            .child(pane)
    }
}
