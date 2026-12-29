use super::*;
use crate::cloud::{Action as A, Form};

const RED: u32 = 0xa33545;

fn field(label: &'static str, input: &Entity<InputState>, index: isize, mask: bool) -> Div {
    col()
        .flex_1()
        .min_w_0()
        .gap(px(5.))
        .child(text(label, 13., SUB).font_weight(FontWeight::MEDIUM))
        .child(
            Input::new(input)
                .tab_index(index)
                .when(mask, |i| i.mask_toggle()),
        )
}

fn switch(
    cx: &Context<Desk>,
    id: &'static str,
    label: &'static str,
    action: A,
    on: bool,
) -> Stateful<Div> {
    button(cx, id, Act::Cloud(action))
        .debug_selector(move || id.into())
        .gap(px(9.))
        .h(px(32.))
        .px(px(8.))
        .hover(|s| s.bg(rgb(SIDE)))
        .child(
            row()
                .w(px(32.))
                .h(px(19.))
                .rounded_full()
                .px(px(3.))
                .bg(rgb(if on { VIOLET } else { 0xb3afc9 }))
                .when(on, |r| r.justify_end())
                .child(div().size(px(13.)).rounded_full().bg(rgb(WHITE))),
        )
        .child(text(label, 13., if on { DEEP } else { SUB }).font_weight(FontWeight::SEMIBOLD))
}

fn confirm(cx: &Context<Desk>, title: &'static str, note: String, label: &'static str) -> Div {
    row()
        .flex_none()
        .gap(px(12.))
        .rounded(px(11.))
        .px(px(15.))
        .py(px(10.))
        .bg(rgb(0xffedec))
        .child(icon("alert", 18., RED))
        .child(
            col()
                .flex_1()
                .min_w_0()
                .gap(px(3.))
                .child(text(title, 14., RED).font_weight(FontWeight::SEMIBOLD))
                .child(
                    text(note.clone(), 12.5, SUB)
                        .truncate()
                        .id("object-name")
                        .tooltip(move |w, cx| Tooltip::new(note.clone()).build(w, cx)),
                ),
        )
        .child(
            button(cx, "cancel-deletion", Act::Cloud(A::Cancel))
                .h(px(32.))
                .px(px(12.))
                .child(text("Annuler", 13., INK)),
        )
        .child(
            button(cx, "confirm-deletion", Act::Cloud(A::Confirm))
                .h(px(32.))
                .bg(rgb(RED))
                .px(px(14.))
                .child(text(label, 13., WHITE)),
        )
}

impl Desk {
    pub(super) fn placement_panel(&self, mut card: Div, cx: &Context<Self>) -> Div {
        use crate::cloud::Placement;
        let Some(cfg) = &self.drive.config else {
            return card;
        };
        let count = self.awaiting.len();
        let name = if count == 1 {
            self.awaiting[0].name.clone()
        } else {
            format!("{count} torrents sélectionnés")
        };
        let device = if cfg!(windows) { "ce PC" } else { "ce Mac" };
        card = card.child(text(name, 14., SUB).truncate());
        let choices = [
            (
                "s3-only",
                Placement::Cloud,
                "cloud",
                "S3 uniquement".into(),
                format!("Sans copie locale · {}", cfg.label()),
            ),
            (
                "s3-both",
                Placement::Both,
                "download",
                format!("S3 et {device}"),
                format!("Copie locale et envoi vers {}", cfg.label()),
            ),
            (
                "pc-only",
                Placement::Local,
                "folder",
                format!("Sur {device} uniquement"),
                self.folder.root.display().to_string(),
            ),
        ];
        for (id, mode, glyph, label, note) in choices {
            card = card.child(
                button(cx, id, Act::Place(mode))
                    .debug_selector(move || id.into())
                    .justify_start()
                    .p(px(14.))
                    .gap(px(12.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(WHITE))
                    .hover(|r| r.bg(rgb(0xf4f1ff)).border_color(rgb(VIOLET)))
                    .child(
                        row()
                            .size(px(38.))
                            .rounded(px(11.))
                            .justify_center()
                            .bg(rgb(PALE))
                            .child(icon(glyph, 20., DEEP)),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.))
                            .child(text(label, 15., INK).font_weight(FontWeight::SEMIBOLD))
                            .child(text(note, 12.5, SUB).truncate()),
                    )
                    .child(icon("chevron-right", 17., SUB)),
            );
        }
        card.child(
            col()
                .gap(px(6.))
                .child(
                    row()
                        .gap(px(7.))
                        .child(icon(if cfg.encrypt { "lock" } else { "cloud" }, 15., DEEP))
                        .child(text(
                            if cfg.encrypt {
                                "Contenu et noms chiffrés sur S3 en AES-256."
                            } else {
                                "La copie S3 sera envoyée sans chiffrement AES."
                            },
                            13.,
                            DEEP,
                        )),
                )
                .child(text(
                    "Envoi S3 en HTTPS direct. Le fournisseur voit ton IP de sortie.",
                    13.,
                    SUB,
                )),
        )
    }

    fn drive_form(&self, f: &Form, cx: &Context<Self>) -> Div {
        let linked = self.drive.config.is_some();
        let mut side = col()
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(rgb(0xf2efff))
            .child(
                img("art/sky.svg")
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Fill),
            )
            .child(
                text("Mon stockage", 22., INK)
                    .font_weight(FontWeight::BOLD)
                    .mt(px(28.))
                    .mx(px(25.))
                    .mb(px(22.)),
            );
        for (step, label, glyph) in [(false, "Connexion", "cloud"), (true, "Chiffrement", "lock")] {
            let active = f.security == step;
            side = side.child(
                button(
                    cx,
                    ("storage-step", step as usize),
                    Act::Cloud(A::Security(step)),
                )
                .mx(px(16.))
                .mb(px(7.))
                .p(px(12.))
                .justify_start()
                .gap(px(10.))
                .rounded(px(12.))
                .when(active, |r| r.bg(rgb(WHITE)).shadow_xs())
                .hover(|r| r.bg(rgba(0xffffffbd)))
                .child(icon(glyph, 19., if active { VIOLET } else { SUB }))
                .child(
                    text(label, 14., if active { DEEP } else { SUB })
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(div().flex_1())
                .when(active, |r| r.child(icon("chevron-right", 15., DEEP))),
            );
        }
        side = side
            .child(col().mx(px(16.)).mt(px(12.)).rounded(px(14.)).p(px(10.)).gap(px(4.)).bg(rgba(0xffffffc0))
                .child(switch(cx,"online-art","Bannières",A::Covers,!f.offline_art).justify_start())
                .child(text("Titres recherchés sur Cinemeta, même après déchiffrement. Images de MetaHub.",12.,SUB).px(px(8.)).pb(px(5.))))
            .child(div().flex_1())
            .child(col().items_center().mb(px(24.)).child(moka::view(&self.cat, 0.4)));
        let mut content = col().gap(px(16.)).flex_none().child(
            col()
                .gap(px(5.))
                .child(
                    text(
                        if f.security {
                            "Protéger mes fichiers"
                        } else if linked {
                            "Connexion au bucket"
                        } else {
                            "Lier un bucket"
                        },
                        22.,
                        INK,
                    )
                    .font_weight(FontWeight::BOLD),
                )
                .child(text(
                    if f.security {
                        "Seule la copie envoyée vers S3 est concernée."
                    } else {
                        "Utilise les clés S3 avec accès en lecture et en écriture."
                    },
                    13.,
                    SUB,
                )),
        );
        if f.security {
            content=content
                .child(col().p(px(13.)).gap(px(5.)).rounded(px(13.)).bg(rgb(PAPER))
                    .child(switch(cx,"s3-aes","Chiffrer avant l’envoi",A::ToggleEncrypt,f.encrypt).justify_start())
                    .child(text("AES-256-GCM protège le contenu, le nom et les dossiers. La taille des objets reste visible.",13.,SUB).px(px(8.))))
                .child(field("Clé de chiffrement",&f.password,7,true).flex_none())
                .child(text("Garde une copie de ta clé. Sans elle, les fichiers chiffrés sont irrécupérables. Tu peux aussi saisir une ancienne clé pour les relire.",13.,SUB))
                .child(row().gap(px(9.)).child(icon("lock",16.,DEEP)).child(text("Les clés S3 et AES sont enregistrées en clair dans s3.json sur cet appareil.",13.,DEEP).flex_1()));
        } else {
            let mut providers = row().p(px(4.)).gap(px(4.)).bg(rgb(SIDE)).rounded(px(12.));
            for (id, label, r2) in [
                ("provider-r2", "Cloudflare R2", true),
                ("provider-s3", "S3 compatible", false),
            ] {
                let selected = f.r2 == r2;
                providers = providers.child(
                    button(cx, id, Act::Cloud(A::Provider(r2)))
                        .debug_selector(move || id.into())
                        .flex_1()
                        .h(px(34.))
                        .gap(px(8.))
                        .when(selected, |s| s.bg(rgb(WHITE)).shadow_xs())
                        .hover(|s| s.bg(rgba(0xffffffaa)))
                        .child(icon(
                            if r2 { "cloud" } else { "globe" },
                            17.,
                            if !selected {
                                SUB
                            } else if r2 {
                                0xe77723
                            } else {
                                VIOLET
                            },
                        ))
                        .child(
                            text(label, 14., if selected { INK } else { SUB })
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                );
            }
            content = content
                .child(providers)
                .child(
                    row()
                        .gap(px(14.))
                        .child(field(
                            if f.r2 {
                                "ID de compte Cloudflare ou URL R2"
                            } else {
                                "Point d’accès HTTPS"
                            },
                            &f.endpoint,
                            1,
                            false,
                        ))
                        .when(!f.r2, |r| {
                            r.child(
                                div()
                                    .w(px(150.))
                                    .child(field("Région", &f.region, 2, false)),
                            )
                        }),
                )
                .child(
                    row()
                        .gap(px(14.))
                        .child(field("Nom du bucket", &f.bucket, 3, false))
                        .child(field("Nom affiché (facultatif)", &f.alias, 4, false)),
                )
                .child(
                    row()
                        .gap(px(14.))
                        .child(field("Identifiant de clé", &f.access, 5, true))
                        .child(field("Clé secrète", &f.secret, 6, true)),
                );
        }
        let actions = if self.drive.unlink {
            confirm(
                cx,
                "Dissocier ce bucket ?",
                "Les clés locales seront effacées. Les objets resteront en ligne.".into(),
                "Dissocier",
            )
        } else if f.security {
            row()
                .justify_between()
                .child(
                    button(cx, "previous", Act::Cloud(A::Security(false)))
                        .gap(px(7.))
                        .p(px(10.))
                        .hover(|s| s.bg(rgb(PAPER)))
                        .child(icon("arrow-left", 16., SUB))
                        .child(text("Retour", 14., SUB)),
                )
                .child(
                    pill(
                        cx,
                        "save-cloud",
                        "check",
                        if linked {
                            "Enregistrer"
                        } else {
                            "Lier le bucket"
                        },
                        Act::Cloud(A::Save),
                        true,
                    )
                    .debug_selector(|| "s3-save".into()),
                )
        } else {
            row()
                .when(linked, |r| {
                    r.child(
                        button(cx, "unlink", Act::Cloud(A::Unlink))
                            .p(px(8.))
                            .hover(|s| s.bg(rgb(0xffedec)))
                            .child(text("Dissocier", 13., RED)),
                    )
                })
                .child(div().flex_1())
                .child(
                    pill(
                        cx,
                        "security-next",
                        "arrow-right",
                        "Continuer",
                        Act::Cloud(A::Security(true)),
                        true,
                    )
                    .debug_selector(|| "security-next".into()),
                )
        };
        let right = col()
            .h_full()
            .flex_1()
            .min_w_0()
            .px(px(28.))
            .py(px(26.))
            .gap(px(20.))
            .child(
                col()
                    .id(if f.security {
                        "key-step"
                    } else {
                        "connection-step"
                    })
                    .overflow_y_scroll()
                    .min_h_0()
                    .flex_1()
                    .child(content),
            )
            .child(actions.flex_none());
        col()
            .size_full()
            .px(px(32.))
            .pb(px(26.))
            .pt(px(6.))
            .items_center()
            .child(
                row()
                    .size_full()
                    .max_w(px(914.))
                    .max_h(px(548.))
                    .rounded(px(23.))
                    .bg(rgb(WHITE))
                    .shadow_sm()
                    .border_1()
                    .border_color(rgb(LINE))
                    .overflow_hidden()
                    .child(div().w(px(232.)).h_full().flex_none().child(side))
                    .child(right),
            )
    }

    pub(super) fn drive_view(&mut self, window: &Window, cx: &Context<Self>) -> Div {
        let online = self.online();
        if let Some(f) = &self.drive.form {
            return self.drive_form(f, cx);
        }
        let vpn = self.vpn_button(cx);
        let drive = &mut self.drive;
        let Some(cfg) = &drive.config else {
            return col();
        };
        let busy = drive.busy();
        let listing = drive.listing();
        let filter = drive.prefix.read(cx).value().trim().to_lowercase();
        let mut videos = Vec::new();
        let mut docs = Vec::new();
        let mut total = 0;
        for (i, obj) in drive.objects.iter().enumerate() {
            let file = obj.name.as_ref().unwrap_or(&obj.key);
            let clip = cinema::Clip::from_object(obj);
            if !filter.is_empty()
                && !file.to_lowercase().contains(&filter)
                && !clip
                    .as_ref()
                    .is_some_and(|c| drive.cinema.title(c).to_lowercase().contains(&filter))
            {
                continue;
            }
            if let Some(clip) = clip {
                videos.push((i, clip))
            } else {
                docs.push(i)
            }
            total += obj.size;
        }
        let count = videos.len() + docs.len();
        let details = format!(
            "{} · {} · {}",
            cfg.bucket,
            cfg.region,
            if cfg.encrypt {
                "AES-256 activé"
            } else {
                "Sans chiffrement AES"
            }
        );
        let mut view = col()
            .size_full()
            .px(px(33.))
            .pt(px(24.))
            .pb(px(14.))
            .gap(px(20.))
            .child(
                row()
                    .gap(px(10.))
                    .flex_none()
                    .child(
                        button(cx, "back-library", Act::Cloud(A::Back))
                            .debug_selector(|| "arrow-left".into())
                            .size(px(39.))
                            .rounded_full()
                            .bg(rgb(WHITE))
                            .border_1()
                            .border_color(rgb(LINE))
                            .hover(|s| s.bg(rgb(PALE)))
                            .child(icon("arrow-left", 19., DEEP))
                            .tooltip(|w, cx| Tooltip::new("Retour à la bibliothèque").build(w, cx)),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .id("bucket-name")
                            .child(
                                text(cfg.label().to_owned(), 21., INK)
                                    .font_weight(FontWeight::BOLD)
                                    .truncate(),
                            )
                            .child(
                                row()
                                    .gap(px(5.))
                                    .when(cfg.encrypt, |r| r.child(icon("lock", 12., SUB)))
                                    .child(
                                        text(
                                            if !drive.loaded {
                                                cfg.bucket.clone()
                                            } else {
                                                format!(
                                                    "{} fichier{}  ·  {}",
                                                    count,
                                                    if count > 1 { "s" } else { "" },
                                                    bytes(total)
                                                )
                                            },
                                            12.,
                                            SUB,
                                        )
                                        .truncate(),
                                    ),
                            )
                            .tooltip(move |w, cx| Tooltip::new(details.clone()).build(w, cx)),
                    )
                    .when(!drive.filter.is_empty(), |r| {
                        r.child(
                            button(cx, "all-objects", Act::Cloud(A::Open))
                                .p(px(7.))
                                .hover(|s| s.bg(rgb(PALE)))
                                .child(text("Tout le bucket", 13., DEEP)),
                        )
                    })
                    .child(
                        div()
                            .w(px(252.))
                            .min_w_0()
                            .child(Input::new(&drive.prefix).cleanable(true)),
                    )
                    .child(tool(
                        cx,
                        "drive-filter",
                        "refresh",
                        "Actualiser",
                        Act::Cloud(A::Refresh),
                    ))
                    .child(tool(
                        cx,
                        "drive-edit",
                        "settings-2",
                        "Réglages S3",
                        Act::Cloud(A::Edit),
                    ))
                    .child(div().w(px(1.)).h(px(21.)).bg(rgb(LINE)).mx(px(5.)))
                    .child(vpn),
            )
            .when(!online, |d| {
                d.child(text(
                    "Connexion requise pour parcourir ce bucket.",
                    14.,
                    DEEP,
                ))
            })
            .when(!drive.status.is_empty() && !listing, |d| {
                d.child(
                    row()
                        .gap(px(8.))
                        .flex_none()
                        .child(
                            text(drive.status.clone(), 13., DEEP)
                                .flex_1()
                                .min_w_0()
                                .truncate(),
                        )
                        .when(busy, |r| {
                            r.child(
                                button(cx, "cancel-cloud", Act::Cloud(A::Cancel))
                                    .child(text("Annuler", 13., RED)),
                            )
                        }),
                )
            });
        if listing {
            let initial = drive.objects.is_empty();
            let label = row()
                .justify_center()
                .h(px(24.))
                .gap(px(4.))
                .child(text("Chargement", 16., INK).font_weight(FontWeight::SEMIBOLD))
                .children((0usize..3).map(|i| {
                    div()
                        .size(px(4.))
                        .rounded_full()
                        .bg(rgb(VIOLET))
                        .with_animation(
                            ("loading-dot", i),
                            Animation::new(Duration::from_millis(1150)).repeat(),
                            move |d, t| {
                                let wave = ((t - i as f32 * 0.13) * std::f32::consts::TAU)
                                    .sin()
                                    .max(0.);
                                d.relative()
                                    .top(px(4. - wave * 5.))
                                    .opacity(0.42 + 0.58 * wave)
                            },
                        )
                }));
            let cancel = button(cx, "cancel-list", Act::Cloud(A::Cancel))
                .debug_selector(|| "cancel-list".into())
                .rounded_full()
                .px(px(18.))
                .h(px(34.))
                .bg(rgb(WHITE))
                .border_1()
                .border_color(rgb(LINE))
                .hover(|s| s.bg(rgb(PALE)))
                .child(text("Annuler", 13., DEEP).font_weight(FontWeight::SEMIBOLD));
            if initial {
                return view.child(
                    col()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .debug_selector(|| "bucket-loading".into())
                        .pb(px(36.))
                        .child(moka::view(&self.cat, 0.68))
                        .child(label.mt(px(6.)))
                        .child(cancel.mt(px(18.))),
                );
            }
            // Keep the current files usable when fetching another page.
            view = view.child(
                row()
                    .justify_center()
                    .gap(px(12.))
                    .child(moka::view(&self.cat, 0.25))
                    .child(label)
                    .child(cancel),
            );
        }
        if let Some(key) = &drive.confirm {
            view = view.child(confirm(
                cx,
                "Supprimer cet objet du bucket ?",
                drive
                    .objects
                    .iter()
                    .find(|o| o.key == *key)
                    .and_then(|o| o.name.as_ref())
                    .unwrap_or(key)
                    .clone(),
                "Supprimer",
            ));
        }
        let mut rows = col()
            .id("cloud-files")
            .overflow_y_scroll()
            .track_scroll(&drive.scroll)
            .flex_1()
            .min_h_0();
        let size = window.viewport_size();
        let width = f32::from(size.width) - 66.;
        let columns = ((width + 14.) / 279.).floor().clamp(2., 6.) as usize;
        let height = ((width + 14.) / columns as f32 - 14.) * 0.57;
        let scroll = -f32::from(drive.scroll.offset().y);
        drive.cinema.begin_frame();
        for (index, clips) in videos.chunks(columns).enumerate() {
            let y = (height + 14.) * index as f32 - scroll;
            let nearby = y >= -2. * height - 34. && y <= f32::from(size.height) + height;
            let mut strip = row().h(px(height)).mb(px(14.)).gap(px(14.)).flex_none();
            for (i, clip) in clips {
                if nearby && online && !cfg.offline_art {
                    drive.cinema.want(clip)
                }
                strip = strip.child(banner(cx, *i, clip, drive, nearby));
            }
            for _ in clips.len()..columns {
                strip = strip.child(div().flex_1())
            }
            rows = rows.child(strip);
        }
        if !docs.is_empty() {
            rows = rows.child(
                row()
                    .gap(px(9.))
                    .flex_none()
                    .h(px(42.))
                    .child(text("Autres documents", 16., INK).font_weight(FontWeight::SEMIBOLD))
                    .child(text(docs.len().to_string(), 13., SUB)),
            );
        }
        for i in docs {
            let obj = &drive.objects[i];
            let sealed = obj.key.ends_with(".rottent-aes");
            let display = obj.name.as_ref().unwrap_or(&obj.key);
            let (folder, name) = display.rsplit_once('/').unwrap_or(("", display));
            let locked = sealed && obj.name.is_none();
            let tooltip = display.clone();
            rows = rows.child(
                row()
                    .h(px(62.))
                    .flex_none()
                    .px(px(16.))
                    .gap(px(12.))
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(icon(if sealed { "lock" } else { "file" }, 18., DEEP))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .id(("object", i))
                            .child(
                                text(
                                    if locked {
                                        "Fichier verrouillé".to_owned()
                                    } else {
                                        name.to_owned()
                                    },
                                    14.,
                                    INK,
                                )
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate(),
                            )
                            .child(
                                text(
                                    if locked {
                                        format!("Clé requise ou incorrecte · {}", obj.key)
                                    } else if folder.is_empty() {
                                        "Racine du bucket".to_owned()
                                    } else {
                                        folder.to_owned()
                                    },
                                    12.,
                                    SUB,
                                )
                                .truncate(),
                            )
                            .tooltip(move |w, cx| Tooltip::new(tooltip.clone()).build(w, cx)),
                    )
                    .child(text(bytes(obj.size), 13., SUB))
                    .child(tool(
                        cx,
                        ("get", i),
                        "download",
                        "Télécharger dans « Terminés »",
                        Act::Cloud(A::Get(i)),
                    ))
                    .child(tool(
                        cx,
                        ("delete", i),
                        "bin",
                        "Supprimer du bucket",
                        Act::Cloud(A::Delete(i)),
                    )),
            );
        }
        if drive.more && !busy {
            rows = rows.child(row().flex_none().justify_center().p(px(12.)).child(pill(
                cx,
                "drive-more",
                "chevron-down",
                "Afficher la suite",
                Act::Cloud(A::More),
                false,
            )));
        }
        if count == 0 && !busy && online {
            let (title, hint) = if !drive.loaded {
                (
                    "La liste est indisponible",
                    "Actualise la bibliothèque pour réessayer.",
                )
            } else if !filter.is_empty() {
                (
                    "Aucun fichier correspondant",
                    "Essaie un autre titre ou efface le filtre.",
                )
            } else if !drive.filter.is_empty() {
                (
                    "Aucun fichier ici",
                    "Ouvre tout le bucket pour voir les autres fichiers.",
                )
            } else {
                (
                    "Ton bucket est vide",
                    "Choisis S3 en ajoutant un torrent pour le retrouver ici.",
                )
            };
            rows = rows.child(
                col()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .gap(px(7.))
                    .pb(px(28.))
                    .child(moka::view(&self.cat, 0.57))
                    .child(text(title, 22., INK).font_weight(FontWeight::BOLD))
                    .child(text(hint, 14., SUB)),
            );
        }
        view.child(rows)
    }
}

fn banner(
    cx: &Context<Desk>,
    i: usize,
    clip: &cinema::Clip,
    drive: &cloud::Drive,
    nearby: bool,
) -> Stateful<Div> {
    let obj = &drive.objects[i];
    let path = obj.name.as_ref().unwrap_or(&obj.key).clone();
    let title = drive.cinema.title(clip);
    let mut details = Vec::new();
    if let Some(ep) = &clip.episode {
        details.push(ep.clone())
    } else if let Some(year) = drive.cinema.year(clip) {
        details.push(year.to_string())
    }
    details.push(clip.format.clone());
    details.push(bytes(obj.size));
    let backdrops = [0x4e3fa2, 0x236779, 0x8c4969, 0x425896, 0x976045, 0x265f56];
    let tone = backdrops[i % backdrops.len()];
    let action = |id: &'static str, art: &'static str, tip: &'static str, act: A| {
        button(cx, (id, i), Act::Cloud(act))
            .opacity(0.)
            .group_hover("film", |s| s.opacity(1.))
            .size(px(30.))
            .rounded_full()
            .bg(rgba(0x0d0b1aa8))
            .hover(|s| s.bg(rgb(if art == "bin" { RED } else { VIOLET })))
            .child(icon(art, 16., WHITE))
            .tooltip(move |w, cx| Tooltip::new(tip).build(w, cx))
    };
    col()
        .id(("play-s3", i))
        .group("film")
        .flex_1()
        .min_w_0()
        .h_full()
        .relative()
        .rounded(px(15.))
        .overflow_hidden()
        .cursor_pointer()
        .bg(linear_gradient(
            140.,
            linear_color_stop(rgb(tone), 0.),
            linear_color_stop(rgb(0x17142f), 1.),
        ))
        .map(|card| match drive.cinema.image(clip).filter(|_| nearby) {
            Some(image) => card.child(
                img(image)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .rounded(px(15.))
                    .object_fit(ObjectFit::Cover),
            ),
            None => card
                .child(
                    div()
                        .absolute()
                        .size(px(200.))
                        .top(px(-95.))
                        .right(px(-35.))
                        .rounded_full()
                        .bg(rgba(0xffffff0d))
                        .border_1()
                        .border_color(rgba(0xffffff24)),
                )
                .child(
                    div()
                        .absolute()
                        .size(px(160.))
                        .top(px(-67.))
                        .right(px(-19.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgba(0xffffff29)),
                ),
        })
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(15.))
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(rgba(0x09071600), 0.25),
                    linear_color_stop(rgba(0x090716f5), 1.),
                )),
        )
        .child(
            row()
                .absolute()
                .left(px(12.))
                .right(px(12.))
                .top(px(11.))
                .gap(px(6.))
                .when_some(clip.quality.clone(), |r, q| {
                    r.child(
                        text(q, 11., WHITE)
                            .font_weight(FontWeight::BOLD)
                            .bg(rgba(0x111020a6))
                            .rounded(px(6.))
                            .px(px(7.))
                            .py(px(3.)),
                    )
                })
                .child(div().flex_1())
                .child(action(
                    "get",
                    "download",
                    "Télécharger dans « Terminés »",
                    A::Get(i),
                ))
                .child(action("delete", "bin", "Supprimer du bucket", A::Delete(i))),
        )
        .child(
            row()
                .absolute()
                .left(px(15.))
                .right(px(15.))
                .bottom(px(14.))
                .gap(px(10.))
                .child(
                    row()
                        .justify_center()
                        .size(px(37.))
                        .rounded_full()
                        .flex_none()
                        .bg(rgba(0xffffff33))
                        .group_hover("film", |s| s.bg(rgb(VIOLET)))
                        .child(icon("play", 25., WHITE)),
                )
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(3.))
                        .child(
                            text(title, 17., WHITE)
                                .font_weight(FontWeight::BOLD)
                                .truncate(),
                        )
                        .child(text(details.join("  ·  "), 12., 0xe9e6f4).truncate()),
                ),
        )
        .tooltip(move |w, cx| Tooltip::new(path.clone()).build(w, cx))
        .on_click(cx.listener(move |desk, _, w, cx| desk.act(Act::Cloud(A::Play(i)), w, cx)))
}
