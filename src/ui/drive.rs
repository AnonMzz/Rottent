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
                format!("{} · Sans copie locale", cfg.bucket),
            ),
            (
                "s3-both",
                Placement::Both,
                "download",
                format!("S3 et {device}"),
                "Une copie dans le bucket et une sur le disque".into(),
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
            .child(div().flex_1())
            .child(col().items_center().mb(px(24.)).child(self.cat.clone()));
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
                .child(field("Clé de chiffrement",&f.password,6,true).flex_none())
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
                    field(
                        if f.r2 {
                            "ID de compte Cloudflare ou URL R2"
                        } else {
                            "Point d’accès HTTPS"
                        },
                        &f.endpoint,
                        1,
                        false,
                    )
                    .flex_none(),
                )
                .child(
                    row()
                        .gap(px(14.))
                        .child(field("Nom du bucket", &f.bucket, 2, false))
                        .when(!f.r2, |r| {
                            r.child(
                                div()
                                    .w(px(150.))
                                    .child(field("Région", &f.region, 3, false)),
                            )
                        }),
                )
                .child(
                    row()
                        .gap(px(14.))
                        .child(field("Identifiant de clé", &f.access, 4, true))
                        .child(field("Clé secrète", &f.secret, 5, true)),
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

    pub(super) fn drive_view(&self, cx: &Context<Self>) -> Div {
        let drive = &self.drive;
        if let Some(f) = &drive.form {
            return self.drive_form(f, cx);
        }
        let Some(cfg) = &drive.config else {
            return col();
        };
        let busy = drive.busy();
        let mut view = col()
            .size_full()
            .px(px(33.))
            .pb(px(16.))
            .gap(px(13.))
            .child(
                row()
                    .flex_none()
                    .gap(px(11.))
                    .child(
                        row()
                            .size(px(45.))
                            .justify_center()
                            .rounded(px(14.))
                            .bg(rgb(PALE))
                            .child(icon("cloud", 24., DEEP)),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .child(
                                text(cfg.bucket.clone(), 21., INK)
                                    .font_weight(FontWeight::BOLD)
                                    .truncate(),
                            )
                            .child(text(
                                format!(
                                    "{}  ·  {}",
                                    cfg.region,
                                    if cfg.encrypt {
                                        "AES-256 activé"
                                    } else {
                                        "Sans chiffrement AES"
                                    }
                                ),
                                13.,
                                SUB,
                            )),
                    )
                    .child(pill(
                        cx,
                        "drive-edit",
                        "settings-2",
                        "Réglages",
                        Act::Cloud(A::Edit),
                        false,
                    )),
            )
            .child(
                row()
                    .flex_none()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&drive.prefix).cleanable(true)),
                    )
                    .when(!drive.filter.is_empty(), |r| {
                        r.child(
                            button(cx, "all-objects", Act::Cloud(A::Open))
                                .h(px(36.))
                                .px(px(9.))
                                .hover(|r| r.bg(rgb(SIDE)))
                                .child(text("Tout le bucket", 13., DEEP)),
                        )
                    })
                    .child(pill(
                        cx,
                        "drive-filter",
                        "refresh",
                        "Actualiser",
                        Act::Cloud(A::Refresh),
                        false,
                    )),
            )
            .when(!self.online(), |d| {
                d.child(text("Connecte le VPN pour parcourir ce bucket.", 14., DEEP))
            })
            .when(!drive.status.is_empty(), |d| {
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
        let filter = drive.prefix.read(cx).value().trim().to_lowercase();
        let mut n = 0;
        let mut total = 0;
        let mut rows = col()
            .id("cloud-files")
            .overflow_y_scroll()
            .track_scroll(&drive.scroll)
            .flex_1()
            .min_h_0();
        for (i, obj) in drive.objects.iter().enumerate() {
            let sealed = obj.key.ends_with(".rottent-aes");
            let display = obj.name.as_ref().unwrap_or(&obj.key);
            if !filter.is_empty() && !display.to_lowercase().contains(&filter) {
                continue;
            }
            n += 1;
            total += obj.size;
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
        view.child(
            col()
                .flex_1()
                .min_h_0()
                .bg(rgb(WHITE))
                .border_1()
                .border_color(rgb(LINE))
                .rounded(px(15.))
                .overflow_hidden()
                .child(
                    row()
                        .h(px(42.))
                        .flex_none()
                        .px(px(16.))
                        .gap(px(10.))
                        .bg(rgb(SIDE))
                        .child(
                            text(
                                format!(
                                    "{n} objet{} affiché{}",
                                    if n > 1 { "s" } else { "" },
                                    if n > 1 { "s" } else { "" }
                                ),
                                13.,
                                SUB,
                            )
                            .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(div().flex_1())
                        .child(text(bytes(total), 13., DEEP).font_weight(FontWeight::SEMIBOLD)),
                )
                .when(n == 0 && drive.loaded && !busy, |d| {
                    d.child(text("Aucun objet pour ce chemin.", 14., SUB).p(px(20.)))
                })
                .child(rows),
        )
    }
}
