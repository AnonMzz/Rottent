# Rottent TV

Le [guide de jumelage](../README.md#regarder-sur-apple-tv) décrit l’utilisation quotidienne. Le Mac fournit uniquement des vidéos de Rottent et du bucket lié. Le client tvOS ne contient aucune clé R2 et ne lance aucun transfert BitTorrent.

## Construire

Depuis la racine du dépôt, sur un Mac avec Xcode, le SDK tvOS et XcodeGen, lance `scripts/tvos.sh sim`. Le script récupère TVVLCKit 3.7.3 chez VideoLAN, vérifie son SHA-256, prépare les ressources et génère `tvOS/RottentTV.xcodeproj`. Le simulateur est facultatif pour une distribution sur appareil.

Pour une nouvelle version interne, fournis l’équipe Apple Developer dans `TEAM_ID` et un entier croissant dans `BUILD_NUMBER`. Lance `scripts/tvos.sh archive` pour exporter le paquet signé ou `scripts/tvos.sh upload` pour l’envoyer à la fiche existante. Xcode signe lors de l’export avec le profil de distribution tvOS. Le réglage `testFlightInternalTestingOnly` réserve l’envoi aux tests internes.

Pour créer une première fiche avec l’organiseur, exécute `scripts/tvos-organizer.sh` après l’export signé et ouvre l’archive indiquée. Elle contient l’application signée et les symboles de la même compilation. Choisis **TestFlight Internal Only**. Dans [App Store Connect](https://appstoreconnect.apple.com/), attends le traitement de la version et affecte-la uniquement au compte de test personnel. Ne crée aucun lien public.

## Vérifications

- `cargo test --locked tv::` vérifie le filtrage LAN, le jumelage, la révocation, la lecture locale, la liste des vidéos R2, le routage des blocs et l’annulation.
- `cd native/windows && go test ./cloud` vérifie notamment la lecture aléatoire des deux formats chiffrés Rottent.
- Sur la TV, vérifie le jumelage, une lecture locale puis un fichier chiffré, le saut en pause, les pistes et la reprise. Coupe le partage pour vérifier que la TV ne peut plus recevoir de nouveaux blocs.

Les icônes sont produites à partir du logo Rottent. Le lecteur embarque [TVVLCKit](https://code.videolan.org/videolan/VLCKit) et sa licence LGPL fournie dans `COPYING.txt`.
