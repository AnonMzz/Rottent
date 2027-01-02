# Rottent

Client BitTorrent en Rust et GPUI pour macOS Apple Silicon et Windows x64. OpenVPN est intégré et facultatif sur les deux plateformes. Aucun serveur local, Docker ou WSL à installer.

## Installation

Télécharge l’archive de ta plateforme depuis [les releases publiques de Rottent](https://github.com/AnonMzz/Rottent/releases/latest). Le fichier `SHA256SUMS.txt` permet de vérifier les deux archives.

| Plateforme | Archive | Démarrage |
| --- | --- | --- |
| macOS sur puce Apple | `Rottent-…-manual-macOS-arm64.zip` | Décompresse puis ouvre `Rottent.app`. La signature est locale, sans notarisation. |
| Windows 10 ou 11 x64 | `Rottent-…-manual-Windows-x64.zip` | Extrais tout le dossier et lance `Rottent.exe`. Garde `RottentSession.exe` et le dossier `VideoLAN` à côté de `Rottent.exe`. Les exécutables ne sont pas signés. |

Sur Windows, le moteur OpenVPN fonctionne dans le processus auxiliaire sans pilote réseau ni privilèges administrateur. Si tu actives le VPN, choisis un profil TUN IPv4 avec certificats intégrés, chiffrement AEAD et un bloc `tls-crypt`, `tls-crypt-v2` ou `tls-auth`. Les profils anciens, notamment CBC, et certaines directives avancées sont incompatibles. Les raccourcis utilisent Ctrl sous Windows et ⌘ sur Mac.

## Passer à une nouvelle version

Depuis la v0.4.8, l’installation est manuelle. Rottent ne recherche plus de version sur GitHub et ne lance aucun installateur à la fermeture. Les anciennes archives déjà téléchargées restent sur le disque.

Quitte Rottent avant d’installer la nouvelle version. Si une ancienne version affiche une installation en attente, désactive d’abord **Installer à la fermeture**. Sur Mac, remplace `Rottent.app`. Sur Windows, extrais le ZIP dans un nouveau dossier et lance le nouveau `Rottent.exe`. Avec le même compte utilisateur, Rottent retrouve la bibliothèque, les réglages et les transferts.

## Démarrer

1. Quitte toute version déjà ouverte puis lance Rottent.
2. Clique sur le bouclier dans la barre du haut ou utilise ⌘, pour ouvrir **Connexion réseau**.
   - **VPN** est sélectionné par défaut, y compris après une mise à jour. Importe un profil `.ovpn`, renseigne tes identifiants si nécessaire et clique sur **Se connecter**. Le coupe-circuit bloque BitTorrent tant que le tunnel est indisponible.
   - **Sans VPN** fonctionne sans profil ni identifiants. Confirme avec **Utiliser sans VPN**. Les pairs et les trackers voient alors ton adresse IP de sortie. Rottent conserve ce choix au redémarrage. Pour réactiver le coupe-circuit, clique sur le globe puis sur **VPN**. La session directe s’arrête immédiatement, même sans profil disponible.
3. Utilise **Trouver des torrents** (⌘K), ajoute un lien magnet avec ⌘N ou ouvre un fichier `.torrent` avec ⌘O. Tu peux aussi les ajouter hors connexion. Les transferts en attente démarrent lorsque la session choisie est prête.
4. Clique sur le dossier en bas à droite pour ouvrir la destination actuelle ou sur **Modifier** pour la changer. Le dossier d’une carte ouvre les fichiers de ce torrent. Clique sur la corbeille pour choisir les copies à supprimer.

Sur Mac, double-clique sur un fichier `.torrent` dans le Finder pour l’ajouter à Rottent, même si l’app est déjà ouverte. Si une autre app se lance, sélectionne un fichier `.torrent`, fais ⌘I, puis choisis **Ouvrir avec → Rottent → Tout modifier…**.

⌘F filtre la bibliothèque. Le client peut envoyer des morceaux pendant la réception et arrête le partage une fois le torrent terminé. Le moteur attend un identifiant BitTorrent v1 pour les magnets.

Sur Mac, utilise le menu **Fenêtre** pour réduire l’application (⌘M) ou basculer en plein écran (⌃⌘F). ⌘W et ⌘Q quittent Rottent. Sous Windows, les commandes de fenêtre restent en haut à droite.

## Retirer un torrent

La corbeille ouvre une confirmation. Par défaut, **Retirer de la liste** arrête le transfert et conserve tous ses fichiers. La carte et ses repères de reprise disparaissent. Pour continuer le téléchargement plus tard, utilise plutôt **Pause**.

- **Supprimer du disque** efface les fichiers de ce torrent dans sa destination d’origine. Les autres fichiers du dossier sont conservés.
- **Supprimer de S3** supprime les objets liés au torrent sur le bucket d’origine et annule l’envoi multipart encore référencé, même avec AES. Ouvre une session réseau et relie ce bucket pour utiliser cette option.
- Coche les deux cases pour **Supprimer les deux**. Rottent attend l’arrêt du transfert et la confirmation de S3 avant d’effacer les fichiers locaux. La suppression locale est définitive.

En cas d’erreur, la carte reste disponible pour réessayer. Une suppression déjà effectuée ne peut pas être annulée. Pour un ancien lien magnet sans liste de fichiers, Rottent peut refuser de supprimer une copie qu’il ne sait pas identifier. Le gestionnaire S3 et le dossier de la carte permettent alors de vérifier les fichiers.

## Rechercher des torrents

Ouvre **Trouver des torrents** avec ⌘K sur Mac ou Ctrl+K sur Windows. Clique sur **Ajouter une source**. Rottent ne fournit aucun indexeur par défaut.

- Pour **Torznab**, colle l’URL complète de l’API et, si nécessaire, sa clé. Pour une instance [Jackett](https://github.com/Jackett/Jackett#api-usage) sur cet ordinateur, l’adresse de recherche agrégée peut être `http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab/api`. Tu peux aussi coller l’URL Torznab d’un indexeur Prowlarr. Une clé présente dans le paramètre `apikey` est reprise si le champ dédié est vide. Rottent envoie les mots-clés aux indexeurs Torznab sélectionnés.
- Pour **RSS**, colle l’URL du flux complet, y compris les paramètres d’accès éventuels. Rottent récupère le flux et filtre les titres sur cet appareil. Tous les mots saisis doivent être présents, dans n’importe quel ordre. Seules les entrées encore présentes dans le flux sont consultables.

Enregistre jusqu’à huit sources. À l’ouverture, Rottent demande les nouveautés sans envoyer de mots-clés. La grille ou la liste s’anime jusqu’aux premiers résultats. Tu peux lancer une autre recherche immédiatement. Choisis une source à gauche ou garde **Toutes les sources**, saisis ta recherche puis appuie sur Entrée. Laisse le champ vide pour demander les nouveautés. Le bouton de réglage à droite d’une source permet de la modifier ou de la supprimer.

Rottent affiche jusqu’à 100 résultats par source, regroupe les doublons par empreinte ou lien et classe les résultats par nombre de seeders. Les flèches ↑ et ↓ indiquent les seeders et les leechers lorsque la source les fournit. Clique sur **Ajouter** pour importer le magnet v1 ou récupérer le fichier `.torrent`. Le moteur vérifie le fichier avant de l’ajouter. Les résultats restent en mémoire pendant la session.

**Affiches et couvertures.** La grille montre les images fournies par les flux RSS et Torznab. Survole une carte pour lire le nom complet de la version. Les deux boutons en haut à droite permettent de basculer entre la grille et la liste détaillée. La liste ne lance aucune requête d’image.

- Si une affiche manque et que le flux indique un identifiant IMDb, la grille demande automatiquement l’image à [MetaHub](https://github.com/Stremio/stremio-addon-guide/blob/master/docs/step3.md) avec cet identifiant. Si aucune image n’est disponible, la carte affiche l’initiale du titre.
- Les images distantes utilisent la connexion choisie. La grille charge les images visibles en arrière-plan et en conserve jusqu’à 48 en mémoire. Les formats acceptés sont JPEG, PNG et WebP.

**Réseau et confidentialité.** Les sources marquées **Local** utilisent directement `localhost`, une adresse de boucle locale ou une adresse IPv4 privée explicite. Ces requêtes sont possibles hors VPN. En HTTP, l’URL et la clé circulent en clair sur le réseau local. Le trafic sortant de Jackett ou de Prowlarr dépend de sa propre configuration. Les autres sources et les liens distants exigent HTTPS et utilisent la connexion choisie. Un flux ne peut pas rediriger Rottent vers un autre service local. En mode VPN, les transferts BitTorrent attendent le tunnel.

Les URL et clés sont enregistrées **en clair** dans `indexers.json`, dans le même dossier privé que `vpn.json`. Évite de partager ce fichier. Rottent ne sauvegarde pas l’historique des recherches. Les magnets et les métadonnées des torrents ajoutés peuvent contenir des liens privés.

## Gérer les transferts

Le bouton **Transferts** en bas de la fenêtre permet de régler la file et les débits. Rottent conserve ces paramètres dans la bibliothèque.

- **Total · de 1 à 99** fixe le nombre de torrents actifs de 1 à 99. Un torrent de plusieurs fichiers occupe une seule place. Une place libérée revient au plus ancien torrent admissible en attente.
- **Dont vers S3** limite les torrents en mode S3 uniquement ou mixte, de 1 à 99, dans la limite du total. Avec un total de 8 et une limite S3 de 5, jusqu’à 5 des 8 torrents peuvent envoyer des fichiers au bucket. Laisse le total vide pour ne limiter que S3. Si seule la limite S3 est vide, elle suit le total. Si les deux champs sont vides, les téléchargements locaux sont illimités et les torrents S3 passent un par un. Saisir 0 équivaut à laisser le champ vide.
- Augmenter le nombre de torrents S3 augmente la mémoire utilisée et partage le débit disponible entre davantage de transferts. Sur Mac, la mémoire demandée pour le moteur s’ajuste au nombre de sessions actives, dans la limite du tiers de la mémoire physique et de 16 Gio. Une valeur élevée peut saturer la machine. Réduire la limite remet les torrents excédentaires en attente, en conservant leurs repères de reprise.
- **Réception** et **Envoi** fixent les plafonds BitTorrent en Kio/s. Le minimum est de 64 en réception et de 16 en envoi. Un champ vide ou 0 enlève la limite. Sur macOS, la session locale et chaque torrent vers S3 se partagent le plafond de réception. Quand des torrents locaux sont actifs, leur moteur garde au moins 16 Kio/s pour recevoir un bloc entier. De brèves pointes de débit restent possibles.
- Désactive **Partager avec les pairs** pour arrêter l’envoi de morceaux aux autres clients. Les échanges de contrôle du protocole et les envois HTTPS vers S3 continuent. Sur macOS, changer cette option redémarre la partie BitTorrent locale de la session et peut relancer la vérification des morceaux.

Dans la liste, l’entonnoir (⌘F ou Ctrl+F) filtre les transferts par nom. Le bouton de lecture apparaît pour les vidéos locales des torrents terminés, y compris les copies PC + S3. Si le torrent contient plusieurs vidéos, sélectionne le fichier à lire. La lecture locale et les aperçus fonctionnent hors connexion.

## S3 et Cloudflare R2

1. Clique sur le **nuage** dans la barre du haut. Pour Cloudflare, saisis l’identifiant de compte ou [l’URL du service R2](https://developers.cloudflare.com/r2/api/s3/api/). Rottent utilise la région `auto`. Pour un autre fournisseur, choisis **S3 compatible** et indique son URL HTTPS ainsi que sa région. L’URL ne doit pas contenir le nom du bucket ni de chemin supplémentaire.
2. Renseigne **Nom du bucket** avec le nom exact chez ton fournisseur et saisis les deux clés S3. **Nom affiché** permet de choisir un alias local, par exemple « Mes archives ». Si le champ est vide, Rottent affiche le nom du bucket. Tu peux changer cet alias pendant un transfert. Sur R2, [crée des identifiants](https://developers.cloudflare.com/r2/api/tokens/) limités à ce bucket avec la permission **Object Read & Write**.
3. Clique sur **Continuer**, configure le chiffrement si tu le souhaites, puis choisis **Lier le bucket**. Une session réseau doit être ouverte pour utiliser le stockage. Si tu enregistres la configuration hors ligne, l’accès sera vérifié à la connexion, en cliquant sur le nom de ton stockage.

Quand un bucket est lié, chaque ajout depuis un magnet, un fichier ou la recherche propose trois destinations. Pour plusieurs fichiers .torrent ouverts ensemble, le choix vaut pour la sélection.

| Choix | Sur le disque | Dans le bucket |
| --- | --- | --- |
| S3 uniquement | Aucune copie des fichiers | Un objet par fichier |
| S3 et cet ordinateur | Fichiers en clair dans la destination locale | Copie envoyée pendant le même téléchargement |
| Cet ordinateur uniquement | Téléchargement local classique | Aucun envoi |

**Ajouter une copie locale après coup.** Sur la carte d’un transfert terminé en **S3 uniquement**, clique sur **Copier sur ce Mac** ou **Copier sur ce PC**. Rottent récupère tous les fichiers depuis le bucket, les déchiffre si nécessaire et conserve les sous-dossiers. La carte indique la progression et propose **Annuler**. Une fois la copie complète, le dossier apparaît dans **Terminés** à la destination actuelle et la carte affiche **S3 + disque**. La copie S3 est conservée. Si un dossier porte déjà le même nom, le nouveau reçoit un numéro.

**Réseau.** Les pairs, les trackers et le DHT utilisent la connexion choisie. Dans les deux modes avec S3, Rottent envoie les données directement en HTTPS depuis l’ordinateur. Ce trajet inclut la résolution de l’adresse du stockage, la création et la validation des parties et leur reprise. Le fournisseur S3 voit l’adresse IP de sortie de l’ordinateur. Si un autre VPN est configuré au niveau du système, ses règles continuent de s’appliquer. Les vidéos et leurs aperçus passent également en HTTPS direct. La liste, les restaurations sur disque et les suppressions utilisent la connexion choisie.

La destination est conservée pour chaque transfert. Rottent vérifie les morceaux en mémoire avant envoi et limite la taille d’un morceau à 32 Mio pour ces deux modes. Les fichiers sont rangés sous `Rottent/<identifiant unique>/`. Sans chiffrement, les noms et dossiers restent visibles dans le bucket. Le disque conserve la configuration, les métadonnées et les repères de reprise.

**Progression.** La flèche violette mesure la réception depuis les pairs. La flèche verte mesure les données remises au transport HTTPS vers S3, avec le surcoût éventuel du chiffrement et des nouvelles tentatives. Chaque débit est calculé sur environ trois secondes. La barre suit les données reçues. À côté du nom du bucket, « Fin dans… » estime le temps restant à partir des deux débits, lissés sur les quinze dernières secondes. Les deux étapes avancent en parallèle, donc Rottent affiche la plus longue des deux durées restantes. Au démarrage, l’estimation est provisoire jusqu’au premier envoi. Les confirmations du bucket restent enregistrées pour la reprise. La carte ne passe à 100 % qu’une fois le dernier objet finalisé.

**Débit.** Pour accélérer un torrent, Rottent peut envoyer jusqu’à quatre parties en parallèle. Il réutilise chaque tampon dès que S3 a répondu, même si une partie précédente attend encore sa confirmation. Les confirmations sont enregistrées dans l’ordre pour garantir la reprise. En mode **S3 uniquement**, aucun fichier temporaire de contenu n’est créé sur le disque.

Si « Tampon plein » apparaît souvent, les morceaux vérifiés attendent leur envoi. Le débit de réception finit alors par suivre le débit montant vers le bucket. Pour privilégier un seul torrent, règle **Transferts** sur un seul torrent S3 simultané et vérifie que la réception n’est pas plafonnée. Le réglage d’envoi BitTorrent concerne les pairs, il ne limite pas les envois S3.

**Disque plein.** Si une écriture locale échoue faute de place, la carte indique « Disque plein » et le transfert passe en pause. Libère de l’espace sur le disque concerné, puis clique sur **Reprendre**. La restauration d’un objet depuis S3 se relance depuis le gestionnaire. En mode S3 uniquement, Rottent doit encore pouvoir enregistrer les métadonnées et les repères de reprise sur le disque de l’application.

**Après une interruption**

- En **S3 uniquement**, un fichier de plus de 8 Mio reprend à la dernière partie consécutive enregistrée et vérifiée sur S3, y compris avec AES. Rottent conserve dans `library.json` l’identifiant d’envoi, les reçus de parties et des paramètres de reprise. Il vérifie ces reçus avec [ListParts](https://developers.cloudflare.com/r2/api/s3/api/) à la reconnexion. Laisse la carte dans la bibliothèque et conserve la même clé. Rottent redemande aux pairs les données qui manquent, y compris le morceau qui chevauche le point de reprise. Les données en mémoire non confirmées sont perdues à la fermeture.
- Les parties représentent généralement 8 Mio de données. Leur taille augmente pour respecter la limite de 10 000 parties par objet. Pour un fichier de 5 000 000 000 000 octets, elle est d’environ 477 Mio. Par transfert, Rottent peut garder jusqu’à 64 Mio de morceaux BitTorrent en mémoire et réserver jusqu’à 32 Mio pour les envois S3, hors chiffrement et frais du moteur. Il peut envoyer quatre parties de 8 Mio, trois de 9 à 10 Mio ou deux de 11 à 16 Mio en parallèle. Au-delà, il envoie une partie à la fois en flux continu, sans la charger en entier.
- Les fichiers de 8 Mio ou moins sont envoyés en une requête. En mode **S3 et cet ordinateur**, la reprise reste au début du premier fichier inachevé. Les objets terminés restent en place. Une restauration depuis le gestionnaire S3 vers le disque doit être relancée si elle est interrompue.
- Les envois incomplets occupent de la place chez le fournisseur. [R2 les annule après sept jours par défaut](https://developers.cloudflare.com/r2/objects/upload-objects/#incomplete-upload-lifecycles). Si un envoi expire, le fichier concerné repart du début. Adapte la règle de cycle de vie à la durée des gros transferts. Retirer la carte sans cocher **Supprimer de S3** efface les repères locaux et laisse les objets ainsi que les parties incomplètes sur S3. Utilise **Pause** pour reprendre plus tard. Sur un autre service S3, configure le nettoyage des envois abandonnés.

**Chiffrement facultatif.** La phrase secrète de ton choix sert à dériver une clé par fichier avec Argon2id (sel aléatoire de 16 octets, 3 passages, 32 Mio, parallélisme 2). Chaque objet porte un numéro sous une référence aléatoire, par exemple `Rottent/<identifiant unique>/00000001.rottent-aes`. Le bucket peut voir les tailles, les dates et le nombre d’objets. Les noms, l’arborescence et le contenu sont chiffrés ensemble. Le chemin UTF-8 occupe les 1 024 premiers octets du contenu chiffré, avec un remplissage de zéros. Les petits objets et les fichiers créés en v0.4.3 restent lisibles au format `ROTAES02` avec un flux [DARE v2](https://pkg.go.dev/github.com/minio/sio) en AES-256-GCM. Au-delà de 8 Mio, le format `ROTAES03` ajoute la taille du fichier après le sel et utilise un flux DARE v2 indépendant par partie, avec une clé dérivée par HKDF-SHA-256 liée à l’en-tête et au numéro de partie. Une nouvelle tentative utilise un nouvel aléa. Ces nouveaux objets nécessitent la v0.4.5 ou ultérieure pour la restauration. Rottent lit uniquement le premier bloc chiffré de chaque objet pour afficher son nom. Un objet reste autonome sans fichier annexe. Les titres des torrents restent visibles sur cet ordinateur dans la bibliothèque. **Sauvegarde ta clé séparément** avant de la modifier ou de dissocier le compte. Il faut la clé d’origine pour télécharger un ancien fichier chiffré.

Dans le gestionnaire S3, clique sur **Actualiser** pour parcourir le bucket. Le filtre recherche les noms dans les objets affichés, en local. Le compteur indique la taille des objets affichés. L’icône du nuage sur une carte ouvre les objets de ce torrent. Pour récupérer un seul fichier, utilise le bouton de copie dans **Autres documents** ou la flèche sur une vidéo. Le fichier est déchiffré si nécessaire et enregistré dans **Terminés**. Si la carte S3 contient uniquement ce fichier et que Rottent le reconnaît, elle passe à **S3 + disque**. Une copie isolée extraite d’un transfert de plusieurs fichiers reste indépendante de la carte. Vérifie le chemin avant de confirmer la suppression d’un objet. Dissocier le bucket conserve les objets distants. La corbeille du torrent permet aussi de supprimer ses fichiers en une fois.

### Regarder une vidéo depuis S3

Clique sur le nuage pour afficher les vidéos du bucket. Chaque bannière lance la lecture. Au survol, les boutons en haut à droite permettent de télécharger ou de supprimer le fichier. Les autres fichiers, y compris les objets dont le nom reste verrouillé, apparaissent dans **Autres documents**. La section disparaît si elle est vide.

**Images et titres.** Par défaut, pour les vidéos à l’écran et les lignes voisines, Rottent extrait le titre du nom de fichier et le recherche sur [Cinemeta](https://github.com/Stremio/stremio-addons/blob/master/docs/tutorial/using-cinemeta.md) via la connexion choisie. Cela concerne aussi les titres déchiffrés. Le texte peut comporter des informations personnelles si le fichier est une vidéo privée. MetaHub reçoit l’identifiant du film ou de la série pour fournir l’image. Ni le chemin S3, ni les clés, ni le contenu de la vidéo ne sont nécessaires à ces recherches. Pour désactiver ces requêtes, ouvre **Réglages S3**, désactive **Bannières**, sélectionne **Continuer** puis **Enregistrer**. Sans correspondance ou sans recherche en ligne, le lecteur reste accessible avec le titre local.

**Lecture.** Le lecteur intégré utilise [libVLC](https://www.videolan.org/vlc/libvlc.html). Il lit notamment les conteneurs MKV, MP4, MOV, AVI et WebM, selon les codecs du fichier. Pour la lecture locale, S3 et les aperçus, il sélectionne le décodage selon le codec et la machine. Quand Rottent détecte une surface matérielle, le nom du moteur apparaît à côté du format dans le lecteur (VideoToolbox sur Mac, D3D11VA ou DXVA2 sous Windows). Si le codec ou le profil ne peut pas être accéléré, le lecteur peut utiliser un décodeur logiciel. Le rendu conserve les surfaces matérielles jusqu’en 4K. En logiciel ou au-delà, il est limité à 1 920 × 1 080.

**Préchargement S3.** Dès l’ouverture d’un film ou d’un épisode, Rottent lit le début et charge le reste de la vidéo en arrière-plan, même en pause. En haut à droite du lecteur, **Préchargé** indique le pourcentage du fichier déjà disponible localement, y compris les passages chargés après un saut. À 100 %, la lecture et les aperçus utilisent le cache. Si tu avances au-delà des données disponibles, le lecteur demande directement le passage choisi, puis poursuit le préchargement et récupère les passages manquants.

Le cache temporaire est chiffré avec une clé propre à la lecture. Il peut occuper environ la taille du fichier sur le disque de la destination active. Rottent garde une marge de 1 Gio. Si l’espace manque, si le disque est indisponible ou si les requêtes échouent à plusieurs reprises, **Cache limité** indique la part conservée et le lecteur demande le reste à la volée. Fermer le lecteur arrête le préchargement et libère le cache.

**Accès S3.** L’ouverture du bucket requiert une session réseau active. La vidéo et les aperçus passent directement par HTTPS hors du VPN intégré. La première requête lit au plus 384 Kio et les suivantes jusqu’à 2 Mio chacune. Le préchargement peut consommer le volume de données de la vidéo entière même si tu ne la regardes qu’en partie.

**Miniatures.** Dès que la lecture démarre, Rottent prépare jusqu’à 240 aperçus répartis sur la barre de lecture. Pour S3, cette préparation utilise uniquement les données déjà chargées. Au survol, le lecteur affiche immédiatement l’image la plus proche si elle est disponible. Quand le pointeur s’arrête, il affine l’aperçu à la seconde visée. Cette demande peut nécessiter un accès S3 si le passage manque encore. Les miniatures restent en mémoire jusqu’à la fermeture du lecteur.

Clique ou fais glisser le curseur pour te déplacer. **Espace** met en pause ou reprend, **←** et **→** reculent ou avancent de dix secondes. **↑**, **↓** et **M** règlent le son. **L** ouvre le choix des pistes audio et des sous-titres intégrés. Choisis **Désactivés** pour les masquer. **F** bascule le plein écran. **Échap** ferme le menu ou revient à la page d’origine.

## Regarder sur Apple TV

**Rottent TV** fonctionne sur le même réseau local que le Mac. Le lecteur tvOS est distribué séparément, sur invitation TestFlight interne. Les archives de bureau ne donnent pas accès à la bêta. Les commandes de téléchargement et de suppression restent sur l’ordinateur.

1. Quitte l’ancienne version de Rottent et ouvre celle avec le bouton **Apple TV** en bas de la fenêtre. Active le partage et autorise l’accès au réseau local si macOS le demande. Laisse Rottent ouvert et le Mac éveillé.
2. Pour R2, vérifie que le bucket est lié, que la session réseau est ouverte et que la clé du Mac permet de lire la vidéo. Les fichiers locaux des transferts terminés sont accessibles même hors connexion au bucket.
3. Ouvre l’invitation sur ton téléphone ou ton ordinateur et clique sur **View in TestFlight**. Dans [TestFlight sur l’Apple TV](https://testflight.apple.com/) (tvOS 18 ou ultérieur), choisis **Utiliser un code** et saisis le code de l’invitation. Installe **Rottent TV**, accepte l’accès au réseau local et sélectionne le Mac ou saisis l’adresse IPv4 et le port affichés. Si le réseau change, arrête puis relance le partage.
4. Vérifie les six chiffres sur les deux écrans puis clique sur **Autoriser** sur le Mac. Une seule TV peut être jumelée. **Arrêter le partage** conserve le jumelage. **Oublier l’Apple TV et arrêter** révoque l’accès. Réactive le partage à chaque lancement de Rottent.
5. Sur la TV, choisis **Mac**, **R2** ou **Reprendre**. La loupe filtre les titres et les noms de fichier. Actualise pour voir les nouveaux ajouts. Pendant la lecture, gauche et droite sautent de dix secondes. Bas ouvre les pistes audio et les sous-titres intégrés. Retour ferme le menu ou revient à la bibliothèque.

Le partage utilise HTTPS sur un port local temporaire. Le jumelage associe le certificat du Mac à un jeton conservé dans le trousseau de la TV. Le Mac conserve sa clé privée et l’empreinte du jeton dans le fichier privé `apple-tv.json`. Les clés S3 et AES restent sur le Mac. La TV reçoit les titres et les données vidéo déchiffrées via cette connexion. Les fichiers sont décodés par TVVLCKit. La TV mémorise la position de lecture. Le cache S3 temporaire du Mac peut précharger le film entier pendant la lecture. Évite de rediriger le port sur Internet.

Pour compiler, consulte le [guide tvOS](tvOS/README.md).

## Où sont les fichiers ?

Pour choisir la destination, clique sur **Modifier** en bas à droite, puis **Parcourir…**. Sélectionne un dossier et clique sur **Appliquer**. Le bouton **Par défaut** permet de revenir à **Documents/Rotten**. Si la session est active, **Appliquer et reconnecter** la relance pour prendre en compte le changement.

Le choix est conservé au redémarrage. Rottent crée **En cours** et **Terminés** directement dans le dossier choisi. Les transferts qui n’ont pas encore commencé utilisent cette destination. Les téléchargements déjà commencés, en pause ou terminés conservent leurs fichiers à leur emplacement initial. Pour reprendre sur un disque externe débranché, rebranche-le, redémarre la session et relance le transfert si nécessaire.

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

En mode direct, Rottent lance la session sans lire le profil VPN. En mode VPN, à chaque ouverture, Rottent tente une connexion au dernier profil OpenVPN importé avec les identifiants enregistrés, si le profil en demande. Une fois la session prête, le moteur vérifie les morceaux présents sur le disque et reprend les téléchargements en cours ou en attente. Les torrents terminés ou en pause restent tels quels.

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

Pendant les transferts, le graphique à côté de Moka additionne les débits de tous les torrents actifs. La courbe violette montre la réception et la verte l’envoi, sur la même échelle. Survole le graphique pour lire les deux valeurs à un instant donné. L’historique couvre les 30 dernières secondes et reste en mémoire.

Sur chaque carte locale, la petite courbe retrace le débit reçu récemment. Le temps restant est une estimation calculée à partir des octets restants et du débit courant. Clique sur le nombre de pairs pour ouvrir ou fermer le tableau, y compris en **S3 uniquement** et en mode mixte. Les envois S3 désactivent le partage de morceaux aux pairs. Le débit envoyé dans le tableau concerne uniquement BitTorrent. Le débit vers le bucket apparaît en vert sur la carte.

- Les principaux pays sont regroupés par nombre de connexions. Les adresses privées et non localisées sont indiquées à part et exclues du nombre de pays.
- Chaque colonne permet de trier le tableau. Clique à nouveau pour inverser le sens. Survole le nom de l’opérateur pour voir son nom complet et son numéro de système autonome (ASN).
- Le débit reçu indique ce que ce pair envoie à Rottent. Le débit envoyé indique ce que Rottent lui transmet. Les débits par pair sont lissés sur environ trois secondes. En S3, le relevé est actualisé toutes les 500 ms et à chaque confirmation de partie. Un tiret indique une mesure indisponible.
- Fais défiler les torrents depuis la carte, le résumé des pays, les titres des colonnes ou la barre à droite. Au-delà de quatre pairs, seules les lignes du tableau ont leur propre défilement. Un geste commencé sur la carte continue de déplacer la bibliothèque quand le tableau passe sous le pointeur.

Le pays et l’opérateur sont estimés localement à partir des bases IPv4 [user-country et origin-asn de sapics](https://github.com/sapics/ip-location-db) sous [licence PDDL 1.0](https://opendatacommons.org/licenses/pddl/1-0/). Ils décrivent le réseau de l’adresse visible, qui peut appartenir à un hébergeur ou à un VPN. Il n’y a aucun appel à un service de géolocalisation lors des transferts. Les relevés de pairs restent en mémoire.

Moka baisse ses lunettes au survol. Au repos, il essaie d’attraper le curseur avec sa patte. Clique sur lui pour qu’il te salue. Après quelques secondes sans mouvement, il peut s’assoupir.

## Portée du VPN

En mode direct, Rottent utilise un processus natif distinct par session (`RottentDirect` sur macOS, `RottentSession.exe` sur Windows). Sur Mac, ce mode fonctionne sans démarrer la machine virtuelle. Aucun échec de connexion au VPN ne déclenche ce mode.

En mode VPN, le coupe-circuit concerne le moteur BitTorrent de Rottent. Les autres applications de l’ordinateur conservent leur connexion habituelle. Les pairs voient l’adresse de sortie utilisée par le VPN.

- Utilise un profil autonome OpenVPN TUN, IPv4, TCP ou UDP, avec un bloc `<ca>`. Les clés et certificats doivent être intégrés. Les scripts, les fichiers de clés externes et certaines options avancées ne sont pas pris en charge.
- Rottent retient le premier serveur `remote`. Si le profil contient un nom de domaine, le système le résout avant le tunnel. Un profil avec une adresse IPv4 explicite évite cette résolution.
- Sur macOS, un auxiliaire Swift utilise le [framework Virtualization d’Apple](https://developer.apple.com/documentation/virtualization) pour démarrer une machine Linux temporaire avec deux processeurs virtuels et une quantité de mémoire ajustée aux transferts S3 actifs. Elle n’a aucune carte réseau virtuelle. Seuls les dossiers « En cours » de la destination choisie et des transferts à reprendre sont partagés. Les paramètres et secrets de connexion transitent par un canal virtio privé et sont placés en mémoire dans la machine temporaire.
- Un second canal virtio relaie les paquets OpenVPN vers une adresse IPv4, un port et un protocole choisis avant le démarrage. Un troisième canal est réservé aux connexions TLS des envois S3 et des lectures vidéo en cours. L’interface fixe l’hôte et le port à partir de la configuration du bucket. La machine invitée ne peut transmettre qu’un numéro de tâche pour ouvrir ce canal. Son pare-feu nftables réserve la boucle locale aux processus privilégiés. Le moteur BitTorrent s’exécute sans privilèges après validation du tunnel. Sa seule sortie IP autorisée est `tun0`. IPv6 est désactivé sur les interfaces. Le DNS du moteur utilise `1.1.1.1` via ce tunnel.
- Sous Windows, `RottentSession.exe` est un auxiliaire natif compilé en Go. [go-openvpn](https://github.com/n0madic/go-openvpn) ouvre le tunnel et [gVisor](https://github.com/google/gvisor) fournit une pile TCP/IP en mémoire. Les connexions aux pairs, aux trackers et au DHT de [torrent](https://github.com/anacrolix/torrent) passent par cette pile. Le résolveur du moteur contacte `1.1.1.1` dans le tunnel. Les sources web, UPnP et la découverte locale sont désactivés. Un transport HTTPS distinct utilise le réseau de Windows pour les envois S3, la lecture vidéo et les aperçus. Le blocage repose sur la configuration des transports internes au moteur, sans modification du pare-feu Windows.
- À la perte du VPN, la session s’interrompt. BitTorrent ne bascule jamais sur la connexion directe. Le test local vérifie une coupure simulée et ne garantit pas tous les scénarios de défaillance.

## Publier une version

Le workflow [Release](.github/workflows/release.yml) compile les deux plateformes en parallèle au push d’un tag de version. Le tag détermine la version dans la copie de travail de la CI. Lance par exemple ces commandes pour une prochaine version, après avoir validé les changements.

```sh
git push origin main
git tag v0.4.9
git push origin v0.4.9
```

Un tag comme `v0.4.9-rc.1` crée une préversion. Le lancement manuel dans [GitHub Actions](https://github.com/AnonMzz/Rottent/actions/workflows/release.yml) produit uniquement les archives de test. La publication sur un tag exige la réussite des deux builds et des tests, puis la vérification des deux ZIP.

## Construire et vérifier

### Windows

Utilise Rust stable MSVC x64, Visual Studio Build Tools avec les outils C++ et le SDK Windows incluant `fxc.exe`, Go selon [go.mod](native/windows/go.mod) et PowerShell 7. Le script prépare le dossier portable et son ZIP dans `dist`.

```powershell
./scripts/package-windows.ps1
cargo test --release --locked
```

Les deux scripts de création des paquets intègrent les bibliothèques et modules VideoLAN 3.0.24. Les archives sont vérifiées par SHA-256 et conservées dans `target/native`. Sur Windows, conserve le dossier `VideoLAN` à côté de `Rottent.exe`. Les références aux sources sont dans [NOTICE.txt](scripts/videolan/NOTICE.txt).

### macOS

Sur un Mac Apple Silicon, installe Rust stable récent avec rustup, Xcode, Python 3 et Go selon [go.mod](native/windows/go.mod). La compilation utilise le compilateur Swift et les outils de signature Apple. Le premier lancement du script télécharge Zig et des paquets Alpine Linux dont les empreintes sont vérifiées. Ils sont mis en cache sous `target/native`. La reconstruction ne nécessite pas Docker. L’application produite est signée localement.

```sh
rustup target add aarch64-unknown-linux-musl
scripts/package.sh
open dist/Rottent.app
```

Lance les tests après la construction. Les tests GPUI rouvrent une bibliothèque temporaire et vérifient que seuls les transferts actifs démarrent après confirmation du tunnel.

Le test réseau nécessite OpenSSL et utilise l’auxiliaire signé du paquet macOS. Il démarre un deuxième environnement temporaire qui contient un serveur OpenVPN, un tracker, un pair et un serveur HTTPS simulant S3, avec des certificats et des identifiants de test. Il vérifie l’authentification, la récupération d’un flux et d’une redirection via le tunnel, les débits et l’intégrité du fichier. En TCP, il redémarre le moteur pendant le téléchargement. Le pair ne propose ensuite que les morceaux manquants pour vérifier la réutilisation des données sur disque. En UDP, le script lance aussi le test GPUI de reconnexion, ignoré par un simple `cargo test`. Une sonde de test coupe `tun0` en plein transfert et contrôle le blocage des sorties directes. GPUI attend ensuite le nouveau tunnel et reprend la file avec le moteur du paquet macOS. Le test vérifie que les envois chiffrés en mode S3 seul et mixte atteignent un serveur HTTPS accessible uniquement depuis le Mac. Le test vérifie aussi la lecture chiffrée hors tunnel, les sauts dans la vidéo, l’annulation et les plafonds BitTorrent. La liste, la restauration et la suppression utilisent un second serveur accessible uniquement par le VPN. La sonde coupe également le tunnel pendant la réception en mode S3 seul. Des volumes temporaires de 128 Kio dans la mémoire de l’invité vérifient la remontée des erreurs de disque plein pour un torrent local, une copie mixte et une restauration S3 chiffrée. La sonde et le serveur de test sont absents de l’application livrée.

```sh
tests/run.sh
python3 -u tests/native.py
cargo clippy --locked --all-targets -- -D warnings
cargo fmt --check
cargo fmt --manifest-path worker/Cargo.toml --check
```

Avec FFmpeg et VLC 3 installés sur le Mac, `tests/player.sh` crée un MKV de test silencieux à deux pistes audio et deux pistes de sous-titres. Il vérifie la quantité de données lues au démarrage, le rendu des sous-titres, la pause, les aperçus et la reprise après déplacement. Sur Mac, `ROTTENT_TEST_CODECS=1 tests/player.sh` ajoute deux MKV de test en HEVC 10 bits 4K et VP9. Cette option utilise les encodeurs FFmpeg hevc_videotoolbox et libvpx-vp9.

Le test `tests/native.py` compile les sources de l’auxiliaire Windows pour le Mac de test et les connecte au même serveur OpenVPN local. Il vérifie les transferts TCP et UDP, la reprise et la réaction à une coupure. Il complète les tests Windows exécutés par la CI.

Les tables géographiques sont intégrées à la compilation. Pour actualiser leur instantané, exécute `python3 scripts/countries.py` puis `python3 scripts/networks.py`, vérifie les empreintes des sources enregistrées sous `data/` et reconstruis l’application.

Interface réalisée avec [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui), [GPUI Component et ses icônes](https://github.com/longbridge/gpui-component). Le moteur VPN macOS utilise [librqbit](https://github.com/ikatson/rqbit) et [OpenVPN](https://github.com/OpenVPN/openvpn).
