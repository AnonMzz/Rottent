use super::*;
use crate::tv::Action::*;

impl Desk {
    pub(super) fn tv_button(&self, cx: &Context<Self>) -> Stateful<Div> {
        let color = if self.tv.is_some() { GREEN } else { DEEP };
        let label = if self.tv.as_ref().is_some_and(|t| t.code().is_some()) {
            "Jumeler la TV"
        } else {
            "Apple TV"
        };
        button(cx, "tv", Act::Show(Panel::Tv))
            .gap(px(6.))
            .h(px(30.))
            .px(px(8.))
            .hover(|s| s.bg(rgb(PALE)))
            .child(icon("tv", 17., color))
            .child(text(label, 13., color))
    }

    pub(super) fn tv_panel(&self, card: Div, cx: &Context<Self>) -> Div {
        let hint = |s: &'static str| {
            text(s, 14., SUB)
                .w_full()
                .whitespace_normal()
                .line_height(px(20.))
        };
        let Some(tv) = &self.tv else {
            return card.child(hint("Partage les vidéos terminées de Rottent et celles du bucket S3 ou R2 avec une Apple TV sur ton réseau local. Le Mac doit rester éveillé et Rottent ouvert."))
                .child(hint("La TV a uniquement accès à la lecture. Les clés et le déchiffrement restent sur ce Mac."))
                .child(pill(cx,"start-tv","tv","Activer le partage",Act::Tv(Start),true));
        };
        let status = if tv.playing() {
            "Lecture en cours"
        } else if tv.paired() {
            "Apple TV jumelée"
        } else {
            "En attente de jumelage"
        };
        let mut card = card.child(
            col()
                .p(px(15.))
                .gap(px(6.))
                .bg(rgb(MINT))
                .rounded(px(14.))
                .child(text(status, 16., GREEN).font_weight(FontWeight::SEMIBOLD))
                .child(text(
                    format!("{}:{}", tv.server.address, tv.server.port),
                    14.,
                    INK,
                )),
        );
        if let Some(code) = tv.code() {
            card = card
                .child(hint(
                    "Vérifie que ce code est identique sur l’Apple TV avant de l’autoriser.",
                ))
                .child(
                    text(format!("{}   {}", &code[..3], &code[3..]), 32., DEEP)
                        .font_weight(FontWeight::BOLD),
                )
                .child(
                    row()
                        .gap(px(10.))
                        .child(pill(
                            cx,
                            "tv-deny",
                            "close",
                            "Refuser",
                            Act::Tv(Reject),
                            false,
                        ))
                        .child(pill(
                            cx,
                            "tv-accept",
                            "check",
                            "Autoriser",
                            Act::Tv(Approve),
                            true,
                        )),
                );
        } else if tv.paired() {
            card=card.child(hint("La bibliothèque locale est disponible. Pour accéder à S3 ou R2, garde une session réseau ouverte et le bucket lié avec la bonne clé."))
                .child(pill(cx,"tv-forget","bin","Oublier l’Apple TV et arrêter",Act::Tv(Forget),false));
        } else {
            card=card.child(hint("Ouvre Rottent TV sur le même réseau, puis sélectionne ce Mac. Si nécessaire, saisis l’adresse ci-dessus sur la TV."))
        }
        card.child(pill(
            cx,
            "tv-stop",
            "close",
            "Arrêter le partage",
            Act::Tv(Stop),
            false,
        ))
    }
}
