# Rottent

Client BitTorrent en Rust et GPUI pour macOS Apple Silicon et Windows x64. OpenVPN est intégré aux deux versions. Aucun serveur local, Docker ou WSL à installer.

## Installation

Télécharge l’archive de ta plateforme depuis [les releases du dépôt privé](https://github.com/AnonMzz/Rottent/releases/latest). Le fichier `SHA256SUMS.txt` permet de vérifier les deux archives.

| Plateforme | Archive | Démarrage |
| --- | --- | --- |
| macOS sur puce Apple | `Rottent-…-macOS-arm64.zip` | Décompresse puis ouvre `Rottent.app`. La signature est locale, sans notarisation. |
| Windows 10 ou 11 x64 | `Rottent-…-Windows-x64.zip` | Extrais tout le dossier et lance `Rottent.exe`. Garde `RottentSession.exe` à côté. Les exécutables ne sont pas signés. |

Sur Windows, le moteur OpenVPN fonctionne dans le processus auxiliaire sans pilote réseau ni privilèges administrateur. Choisis un profil TUN IPv4 avec certificats intégrés, chiffrement AEAD et un bloc `tls-crypt`, `tls-crypt-v2` ou `tls-auth`. Les profils anciens, notamment CBC, et certaines directives avancées sont incompatibles. Les raccourcis utilisent Ctrl sous Windows et ⌘ sur Mac.

## Démarrer

1. Quitte toute version déjà ouverte puis lance Rottent.
2. Clique sur le bouton VPN ou utilise ⌘, pour importer un profil `.ovpn`. Renseigne tes identifiants si le profil en demande. Tu peux cliquer sur **Enregistrer** sans te connecter. **Se connecter** enregistre également les deux champs avant de démarrer la session.
3. Utilise **Rechercher** (⌘K), ajoute un lien magnet avec ⌘N ou ouvre un fichier `.torrent` avec ⌘O. Tu peux aussi les ajouter hors connexion. Les transferts en attente démarrent lorsque le tunnel est prêt.
4. Clique sur le dossier en bas à droite pour ouvrir la destination actuelle ou sur **Modifier** pour la changer. Le dossier d’une carte ouvre les fichiers de ce torrent. Retirer un torrent conserve ses fichiers.

⌘F filtre la bibliothèque. Le client peut envoyer des morceaux pendant la réception et arrête le partage une fois le torrent terminé. Le moteur attend un identifiant BitTorrent v1 pour les magnets.

Sur Mac, utilise le menu **Fenêtre** pour réduire l’application (⌘M) ou basculer en plein écran (⌃⌘F). ⌘W et ⌘Q quittent Rottent. Sous Windows, les commandes de fenêtre restent en haut à droite.

## Rechercher des torrents

Ouvre **Rechercher** avec ⌘K sur Mac ou Ctrl+K sur Windows. Clique sur **Ajouter une source**. Rottent ne fournit aucun indexeur par défaut.

- Pour **Torznab**, colle l’URL complète de l’API et, si nécessaire, sa clé. Pour une instance [Jackett](https://github.com/Jackett/Jackett#api-usage) sur cet ordinateur, l’adresse de recherche agrégée peut être `http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab/api`. Tu peux aussi coller l’URL Torznab d’un indexeur Prowlarr. Une clé présente dans le paramètre `apikey` est reprise si le champ dédié est vide. Rottent envoie les mots-clés aux indexeurs Torznab sélectionnés.
- Pour **RSS**, colle l’URL du flux complet, y compris les paramètres d’accès éventuels. Rottent récupère le flux et filtre les titres sur cet appareil. Tous les mots saisis doivent être présents, dans n’importe quel ordre. Seules les entrées encore présentes dans le flux sont consultables.

Enregistre jusqu’à huit sources. Choisis une source à gauche ou garde **Toutes les sources**, saisis ta recherche puis appuie sur Entrée. Laisse le champ vide pour demander les nouveautés. Le bouton de réglage à droite d’une source permet de la modifier ou de la supprimer.

Rottent affiche jusqu’à 100 résultats par source, regroupe les doublons par empreinte ou lien et classe les résultats par nombre de seeders. Les flèches ↑ et ↓ indiquent les seeders et les leechers lorsque la source les fournit. Clique sur **Ajouter** pour importer le magnet v1 ou récupérer le fichier `.torrent`. Le moteur vérifie le fichier avant de l’ajouter. Les résultats restent en mémoire pendant la session.

**Affiches et couvertures.** La grille montre les images fournies par les flux RSS et Torznab. Survole une carte pour lire le nom complet de la version. Les deux boutons en haut à droite permettent de basculer entre la grille et la liste détaillée. La liste ne lance aucune requête d’image.

- Si une affiche manque et que le flux indique un identifiant IMDb, la grille demande automatiquement l’image à [MetaHub](https://github.com/Stremio/stremio-addon-guide/blob/master/docs/step3.md) avec cet identifiant. Si aucune image n’est disponible, la carte affiche l’initiale du titre.
- Les images distantes passent par le VPN intégré. La grille charge les images visibles en arrière-plan et en conserve jusqu’à 48 en mémoire. Les formats acceptés sont JPEG, PNG et WebP.

**Réseau et confidentialité.** Les sources marquées **Local** utilisent directement `localhost`, une adresse de boucle locale ou une adresse IPv4 privée explicite. Ces requêtes sont possibles hors VPN. En HTTP, l’URL et la clé circulent en clair sur le réseau local. Le trafic sortant de Jackett ou de Prowlarr dépend de sa propre configuration. Les autres sources et les liens distants exigent HTTPS et passent par le VPN intégré. Un flux ne peut pas rediriger Rottent vers un autre service local. Les transferts BitTorrent attendent toujours le VPN.

Les URL et clés sont enregistrées **en clair** dans `indexers.json`, dans le même dossier privé que `vpn.json`. Évite de partager ce fichier. Rottent ne sauvegarde pas l’historique des recherches. Les magnets et les métadonnées des torrents ajoutés peuvent contenir des liens privés.

## S3 et Cloudflare R2

1. Clique sur **S3 / R2**. Pour Cloudflare, saisis l’identifiant de compte ou [l’URL du service R2](https://developers.cloudflare.com/r2/api/s3/api/). Rottent utilise la région `auto`. Pour un autre fournisseur, choisis **S3 compatible** et indique son URL HTTPS ainsi que sa région. L’URL ne doit pas contenir le nom du bucket ni de chemin supplémentaire.
2. Indique le bucket existant et ses deux clés S3. Sur R2, [crée des identifiants](https://developers.cloudflare.com/r2/api/tokens/) limités à ce bucket avec la permission **Object Read & Write**.
3. Clique sur **Continuer**, configure le chiffrement si tu le souhaites, puis choisis **Lier le bucket**. Le VPN est nécessaire pour accéder au stockage. Si tu enregistres la configuration hors ligne, l’accès sera vérifié à la connexion, dans **Mon S3**.

Quand un bucket est lié, chaque ajout depuis un magnet, un fichier ou la recherche propose trois destinations. Pour plusieurs fichiers .torrent ouverts ensemble, le choix vaut pour la sélection.

| Choix | Sur le disque | Dans le bucket |
| --- | --- | --- |
| S3 uniquement | Aucune copie des fichiers | Un objet par fichier |
| S3 et cet ordinateur | Fichiers en clair dans la destination locale | Copie envoyée pendant le même téléchargement |
| Cet ordinateur uniquement | Téléchargement local classique | Aucun envoi |

La destination est conservée pour chaque transfert. Les envois S3 passent par le VPN, un torrent à la fois. Rottent vérifie les morceaux en mémoire avant envoi et limite la taille d’un morceau à 32 Mio pour ces deux modes. Les fichiers sont rangés sous `Rottent/<identifiant unique>/`. Sans chiffrement, les noms et dossiers restent visibles dans le bucket. Le disque conserve la configuration, les métadonnées et la progression. Après une pause ou une coupure, la reprise S3 repart au début du premier fichier non confirmé. Les fichiers terminés restent en place. Prévois une règle de nettoyage des [envois multiparties incomplets](https://developers.cloudflare.com/r2/objects/upload-objects/) si la connexion tombe avant leur annulation.

**Chiffrement facultatif.** La phrase secrète de ton choix sert à dériver une clé par fichier avec Argon2id (sel aléatoire de 16 octets, 3 passages, 32 Mio, parallélisme 2). Chaque objet porte un numéro sous une référence aléatoire, par exemple `Rottent/<identifiant unique>/00000001.rottent-aes`. Le bucket peut voir les tailles, les dates et le nombre d’objets. Les noms, l’arborescence et le contenu sont chiffrés ensemble. Après la signature `ROTAES02` et le sel, un flux [DARE v2](https://pkg.go.dev/github.com/minio/sio) en AES-256-GCM contient le chemin UTF-8 complété par des zéros sur 1 024 octets puis les données du fichier. Rottent lit uniquement le premier bloc chiffré de chaque objet pour afficher son nom. Un objet reste autonome sans fichier annexe. Les titres des torrents restent visibles sur cet ordinateur dans la bibliothèque. **Sauvegarde ta clé séparément** avant de la modifier ou de dissocier le compte. Il faut la clé d’origine pour télécharger un ancien fichier chiffré.

Dans **Mon S3**, clique sur **Actualiser** pour parcourir le bucket. Le filtre recherche les noms dans les objets affichés, en local. Le compteur indique la taille des objets affichés. L’icône du nuage sur une carte ouvre les objets de ce torrent. La flèche de téléchargement restaure un fichier dans **Terminés** et le déchiffre si nécessaire. Vérifie le chemin avant de confirmer la suppression d’un objet. Retirer une carte de la file ou dissocier le bucket conserve les objets distants.

## Où sont les fichiers ?

Pour choisir la destination, clique sur **Modifier** en bas à droite, puis **Parcourir…**. Sélectionne un dossier et clique sur **Appliquer**. Le bouton **Par défaut** permet de revenir à **Documents/Rotten**. Si le VPN est actif, **Appliquer et reconnecter** le relance pour prendre en compte le changement.

Le choix est conservé au redémarrage. Rottent crée **En cours** et **Terminés** directement dans le dossier choisi. Les transferts qui n’ont pas encore commencé utilisent cette destination. Les téléchargements déjà commencés, en pause ou terminés conservent leurs fichiers à leur emplacement initial. Pour reprendre sur un disque externe débranché, rebranche-le, reconnecte le VPN et relance le transfert si nécessaire.

Par défaut, Rottent utilise le dossier Documents de ton compte. Les dossiers portent le titre du torrent et les fichiers gardent leurs noms et leur arborescence.

```text
Documents/
└── Rotten/
    ├── En cours/
    │   └── Linux Mint 22.3/
    │       └── Linux Mint 22.3.iso
    ├── Terminés/
    │   └── Blender 5.0/
    │       └── Blender 5.0.zip
    └── Archives/
        └── Ancien téléchargement/
```

Un transfert en pause garde son dossier dans **En cours**. Pour un magnet sans titre, le dossier provisoire s’appelle **Téléchargement**. Quand le moteur libère les fichiers, Rottent déplace le dossier dans **Terminés** avec le titre reçu. Un homonyme reçoit un numéro comme **Blender 5.0 (2)**. Les fichiers déjà présents sont conservés.

Au premier lancement après la mise à jour, Rottent déplace les anciens dossiers identifiés par une empreinte BitTorrent depuis `Downloads/Rottent`. Les fichiers dont la carte avait été retirée vont dans **Archives**, créé uniquement si nécessaire. Les autres dossiers ne bougent pas. macOS peut demander l’accès à Téléchargements pour cette migration et à Documents pour la suite. Si les deux dossiers sont sur des volumes distincts ou qu’un fichier est verrouillé, le déplacement peut échouer. La source est conservée. Relance Rottent après avoir résolu le problème. Pour effectuer le classement hors connexion, lance l’exécutable avec `--organize` quand l’application est fermée.

Si Documents est synchronisé avec iCloud ou OneDrive, les fichiers de Rotten peuvent aussi l’être.

## Reprise automatique

À chaque ouverture, Rottent tente une connexion au dernier profil OpenVPN importé avec les identifiants enregistrés, si le profil en demande. Une fois le tunnel prêt, le moteur vérifie les morceaux présents sur le disque et reprend les téléchargements en cours ou en attente. Les torrents terminés ou en pause restent tels quels.

Si le VPN se coupe pendant un téléchargement, Rottent bloque les transferts et tente de rétablir le tunnel avec le même profil. Le premier essai démarre 2 secondes après la détection de la coupure. Après chaque échec réseau, le délai double jusqu’à 60 secondes entre les essais. Le bouton VPN indique le temps restant. Dans le panneau VPN, tu peux choisir **Réessayer maintenant** ou **Annuler**.

Quand le tunnel est de nouveau prêt, Rottent vérifie les morceaux déjà reçus et reprend les torrents encore actifs. Tu peux modifier la file pendant la coupure. Les torrents en pause, supprimés ou terminés ne redémarrent pas.

Les essais automatiques après coupure concernent une session établie avec au moins un téléchargement actif. Une première connexion qui échoue, des identifiants manquants ou refusés, un certificat rejeté ou un problème d’isolation demandent ton intervention dans le panneau VPN. Les transferts restent alors bloqués. Après une déconnexion manuelle, la prochaine tentative automatique aura lieu à la prochaine ouverture de Rottent.

## Identifiants

Les fichiers de configuration restent sur ton ordinateur.

- macOS utilise `~/Library/Application Support/Rottent/`.
- Windows utilise `%USERPROFILE%\AppData\Local\Rottent\`.

Le fichier `s3.json` contient **en clair** les identifiants du bucket et la phrase secrète AES. Il est protégé comme `vpn.json`. Dissocier le compte supprime ce fichier local.

Le fichier `vpn.json` contient l’identifiant et le mot de passe **en clair**. Il utilise les permissions Unix `0600` sur macOS et hérite des droits du dossier du profil sur Windows. Un programme exécuté sous ton compte ou une personne ayant accès à tes sauvegardes peut lire ces valeurs. Évite de partager ce fichier.

Rottent conserve une copie privée `profile.ovpn` à côté de `vpn.json`. Le profil peut contenir des clés privées. Le fichier d’origine est conservé. Pour appliquer un changement du fichier d’origine, importe-le à nouveau. Les champs sont préremplis uniquement si l’empreinte de la copie correspond. Oublier le profil efface la copie privée. Après déconnexion, utilise **Effacer** dans le panneau VPN pour supprimer les identifiants tout en gardant le profil. Oublier le profil ou le remplacer par un profil différent supprime également les identifiants.

Le fichier séparé `library.json` conserve le chemin et l’empreinte du profil, les magnets, les métadonnées des torrents et leur progression. Il peut contenir des URL privées de trackers.

## Lire une carte

La courbe retrace le débit reçu récemment. Le temps restant est une estimation calculée à partir des octets restants et du débit courant. Clique sur le nombre de pairs pour ouvrir ou fermer le tableau.

- Les principaux pays sont regroupés par nombre de connexions. Les adresses privées et non localisées sont indiquées à part et exclues du nombre de pays.
- Chaque colonne permet de trier le tableau. Clique à nouveau pour inverser le sens. Survole le nom de l’opérateur pour voir son nom complet et son numéro de système autonome (ASN).
- Le débit reçu indique ce que ce pair envoie à Rottent. Le débit envoyé indique ce que Rottent lui transmet. Les compteurs sont échantillonnés toutes les 750 ms et lissés sur environ trois secondes. Un tiret indique une mesure indisponible.
- Fais défiler les torrents depuis la carte, le résumé des pays, les titres des colonnes ou la barre à droite. Au-delà de quatre pairs, seules les lignes du tableau ont leur propre défilement. Un geste commencé sur la carte continue de déplacer la bibliothèque quand le tableau passe sous le pointeur.

Le pays et l’opérateur sont estimés localement à partir des bases IPv4 [user-country et origin-asn de sapics](https://github.com/sapics/ip-location-db) sous [licence PDDL 1.0](https://opendatacommons.org/licenses/pddl/1-0/). Ils décrivent le réseau de l’adresse visible, qui peut appartenir à un hébergeur ou à un VPN. Il n’y a aucun appel à un service de géolocalisation lors des transferts. Les relevés de pairs restent en mémoire.

Moka baisse ses lunettes au survol. Au repos, il essaie d’attraper le curseur avec sa patte. Clique sur lui pour qu’il te salue. Après quelques secondes sans mouvement, il peut s’assoupir.

## Portée du VPN

Le coupe-circuit concerne le moteur BitTorrent de Rottent. Les autres applications de l’ordinateur conservent leur connexion habituelle. Les pairs voient l’adresse de sortie utilisée par le VPN.

- Utilise un profil autonome OpenVPN TUN, IPv4, TCP ou UDP, avec un bloc `<ca>`. Les clés et certificats doivent être intégrés. Les scripts, les fichiers de clés externes et certaines options avancées ne sont pas pris en charge.
- Rottent retient le premier serveur `remote`. Si le profil contient un nom de domaine, le système le résout avant le tunnel. Un profil avec une adresse IPv4 explicite évite cette résolution.
- Sur macOS, un auxiliaire Swift utilise le [framework Virtualization d’Apple](https://developer.apple.com/documentation/virtualization) pour démarrer une machine Linux temporaire avec deux processeurs virtuels et 512 Mio de mémoire. Elle n’a aucune carte réseau virtuelle. Seuls les dossiers « En cours » de la destination choisie et des transferts à reprendre sont partagés. Les paramètres et secrets de connexion transitent par un canal virtio privé et sont placés en mémoire dans la machine temporaire.
- Un second canal virtio relaie les paquets OpenVPN vers une adresse IPv4, un port et un protocole choisis avant le démarrage. La machine invitée ne choisit pas d’autre destination. Son pare-feu nftables réserve la boucle locale aux processus privilégiés. Le moteur BitTorrent s’exécute sans privilèges après validation du tunnel. Sa seule sortie IP autorisée est `tun0`. IPv6 est désactivé sur les interfaces. Le DNS du moteur utilise `1.1.1.1` via ce tunnel.
- Sous Windows, `RottentSession.exe` est un auxiliaire natif compilé en Go. [go-openvpn](https://github.com/n0madic/go-openvpn) ouvre le tunnel et [gVisor](https://github.com/google/gvisor) fournit une pile TCP/IP en mémoire. Les connexions aux pairs, aux trackers et au DHT de [torrent](https://github.com/anacrolix/torrent) passent par cette pile. Le résolveur du moteur contacte `1.1.1.1` dans le tunnel. Les sources web, UPnP et la découverte locale sont désactivés. Le blocage repose sur la configuration des transports internes au moteur, sans modification du pare-feu Windows.
- À la perte de la connexion, les transferts s’interrompent. Aucun mode direct n’est prévu. Le test local vérifie une coupure simulée et ne garantit pas tous les scénarios de défaillance.

## Publier une version

Le workflow [Release](.github/workflows/release.yml) compile les deux plateformes en parallèle au push d’un tag de version. Le tag détermine la version dans la copie de travail de la CI. Lance par exemple ces commandes pour une prochaine version, après avoir validé les changements.

```sh
git push origin main
git tag v0.4.4
git push origin v0.4.4
```

Un tag comme `v0.4.4-rc.1` crée une préversion. Le lancement manuel dans [GitHub Actions](https://github.com/AnonMzz/Rottent/actions/workflows/release.yml) produit uniquement les archives de test. La publication sur un tag exige la réussite des deux builds et des tests, puis la vérification des deux ZIP.

## Construire et vérifier

### Windows

Utilise Rust stable MSVC x64, Visual Studio Build Tools avec les outils C++ et le SDK Windows incluant `fxc.exe`, Go selon [go.mod](native/windows/go.mod) et PowerShell 7. Le script prépare le dossier portable et son ZIP dans `dist`.

```powershell
./scripts/package-windows.ps1
cargo test --release --locked
```

### macOS

Sur un Mac Apple Silicon, installe Rust stable récent avec rustup, Xcode, Python 3 et Go selon [go.mod](native/windows/go.mod). La compilation utilise le compilateur Swift et les outils de signature Apple. Le premier lancement du script télécharge Zig et des paquets Alpine Linux dont les empreintes sont vérifiées. Ils sont mis en cache sous `target/native`. La reconstruction ne nécessite pas Docker. L’application produite est signée localement.

```sh
rustup target add aarch64-unknown-linux-musl
scripts/package.sh
open dist/Rottent.app
```

Lance les tests après la construction. Les tests GPUI rouvrent une bibliothèque temporaire et vérifient que seuls les transferts actifs démarrent après confirmation du tunnel.

Le test réseau nécessite OpenSSL et utilise l’auxiliaire signé du paquet macOS. Il démarre un deuxième environnement temporaire qui contient un serveur OpenVPN, un tracker, un pair et un serveur HTTPS simulant S3, avec des certificats et des identifiants de test. Il vérifie l’authentification, la récupération d’un flux et d’une redirection via le tunnel, les débits et l’intégrité du fichier. En TCP, il redémarre le moteur pendant le téléchargement. Le pair ne propose ensuite que les morceaux manquants pour vérifier la réutilisation des données sur disque. En UDP, le script lance aussi le test GPUI de reconnexion, ignoré par un simple `cargo test`. Une sonde de test coupe `tun0` en plein transfert et contrôle le blocage des sorties directes. GPUI attend ensuite le nouveau tunnel et reprend la file avec le moteur du paquet macOS. Le test vérifie aussi l’envoi S3 chiffré, le mode mixte, la liste, la restauration et la suppression. La sonde et le serveur de test sont absents de l’application livrée.

```sh
tests/run.sh
python3 -u tests/native.py
cargo clippy --locked --all-targets -- -D warnings
cargo fmt --check
cargo fmt --manifest-path worker/Cargo.toml --check
```

Le test `tests/native.py` compile les sources de l’auxiliaire Windows pour le Mac de test et les connecte au même serveur OpenVPN local. Il vérifie les transferts TCP et UDP, la reprise et la réaction à une coupure. Il complète les tests Windows exécutés par la CI.

Les tables géographiques sont intégrées à la compilation. Pour actualiser leur instantané, exécute `python3 scripts/countries.py` puis `python3 scripts/networks.py`, vérifie les empreintes des sources enregistrées sous `data/` et reconstruis l’application.

Interface réalisée avec [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui), [GPUI Component et ses icônes](https://github.com/longbridge/gpui-component). Le moteur macOS utilise [librqbit](https://github.com/ikatson/rqbit) et [OpenVPN](https://github.com/OpenVPN/openvpn).
