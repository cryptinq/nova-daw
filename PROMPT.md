# Trame : un DAW en Rust, fidèle à la vue Arrangement d'Ableton Live

Cahier des charges destiné à Claude Code. Lis cette première partie, jusqu'au premier marqueur `FILE:`, puis exécute l'étape 0. Elle découpe le reste en fichiers que tu liras au moment voulu, pour ne pas saturer ton contexte.

## Mission

Construis **Trame** (nom de code), une application de bureau native en Rust pour Linux, macOS et Windows. C'est une station audio numérique dont le fonctionnement reproduit la vue Arrangement d'Ableton Live 12. Un utilisateur de Live doit y retrouver ses gestes, ses raccourcis et ses réflexes sans rien réapprendre. L'interface garde l'organisation de l'écran de Live, avec un dessin nouveau et plus moderne.

Dans la première version :

- vue Arrangement, Vue Clip, Vue Device, mixer et navigateur ;
- enregistrement et édition audio et MIDI, warp, automation, comping ;
- plugins VST3 et VST2, instruments et effets ;
- devices natifs essentiels, racks et macros ;
- projets, export, freeze et bounce.

Hors périmètre, à ne pas commencer sans mon accord : Session View (lancement de clips, scènes, follow actions, crossfader), Max for Live, vidéo, Push, Link, séparation de stems, systèmes d'accordage, ARA, Audio Units, CLAP, import de fichiers `.als`. Le modèle de données doit quand même permettre d'ajouter la Session View plus tard.

## Règle de fidélité

1. `docs/spec/` décrit le comportement attendu. C'est la référence.
2. Si un point manque ou reste ambigu, lis le chapitre concerné du manuel officiel : `https://www.ableton.com/en/live-manual/12/<chapitre>/`. Ces pages sont très longues (plus de 130 000 caractères) : pose une question précise sur une section précise, sinon la réponse perd les détails.
3. S'il reste un doute, demande-moi. N'invente pas un comportement et ne le remplace pas par l'habitude d'un autre DAW.
4. La référence est Live 12.4. Live 13 est en bêta : ignore ses nouveautés.
5. Reproduis le comportement, jamais les contenus d'Ableton : ni code, ni icônes, ni presets, ni sons, ni textes d'aide, ni logo, ni marque. Les devices natifs portent des noms génériques.

Un astérisque (\*) signale une valeur ou un raccourci écrit de mémoire : confirme-le dans le manuel avant de l'implémenter.

Chapitres utiles : `arrangement-view`, `tracks`, `clip-view`, `audio-clips-tempo-and-warping`, `editing-midi`, `midi-tools`, `using-grooves`, `routing-and-i-o`, `the-mixer`, `recording-new-clips`, `bounce-to-audio`, `comping`, `working-with-instruments-and-effects`, `using-plug-ins`, `instrument-drum-and-effect-racks`, `automation`, `clip-envelopes`, `working-with-the-browser`, `managing-files-and-sets`, `live-audio-effect-reference`, `live-midi-effect-reference`, `live-instrument-reference`, `midi-and-key-remote-control`, `live-keyboard-shortcuts`.

## Méthode de travail

- **Une phase par session.** `docs/plan.md` fixe l'ordre. Au début d'une phase, lis les specs qu'elle cite, propose un plan découpé en tranches verticales testables, et attends mon accord avant de coder.
- **Une tranche, un commit.** `cargo xtask check` doit être vert avant chaque commit.
- **Vérifie avec des preuves.** Audio : rendu hors ligne et mesures. Interface : PNG généré sans écran, que tu ouvres et regardes. Plugins : banc d'essai sur de vrais plugins. Ne dis jamais qu'une chose marche sans avoir lancé la vérification.
- **Rien de factice.** Pas de bouton sans fonction, pas de `todo!()` atteignable, pas de valeur simulée. Ce qui manque est absent de l'interface et listé dans `docs/plan.md`.
- **Lis le code des crates** dans `~/.cargo/registry/src` plutôt que de te fier à ta mémoire : plusieurs API ont changé en 2026.
- **Écarts.** Si une décision de `docs/architecture.md` ne tient pas, arrête-toi, montre la mesure qui le prouve et propose une alternative. Une fois validée, note-la dans `docs/decisions/` en dix lignes maximum.
- **Fin de phase.** Mets à jour `docs/plan.md`, donne la commande de lancement et la liste de ce que je dois tester à l'oreille et à la souris, puis arrête-toi.
- **Langues.** Réponds-moi en français. Code, commentaires et commits en anglais. Textes de l'interface en anglais, avec le vocabulaire de Live, regroupés dans un seul module pour pouvoir les traduire.

## Étape 0

1. Découpe ce fichier avec cette commande (ou un équivalent), sans jamais retaper le texte :

```sh
awk '/^<!-- FILE: .* -->$/ {close(f); f=$3; d=f; if (sub(/\/[^\/]*$/,"",d)) system("mkdir -p " d); printf "" > f; next} f {print > f}' PROMPT.md
```

2. Vérifie que tu obtiens 16 fichiers : `CLAUDE.md`, trois fichiers dans `docs/` et douze dans `docs/spec/`. Fais ensuite `git init` et un premier commit qui contient tout.
3. Pose-moi ces trois questions, et seulement celles-là :
   - Sur quel système est-ce que je développe, et avec quelle interface audio ?
   - L'application sera-t-elle distribuée, et sous quelle licence ? La réponse décide de VST2 et d'ASIO (voir « Licences » dans `docs/architecture.md`).
   - Quel nom définitif remplace « Trame » ?
4. Commence la phase 0.

<!-- FILE: CLAUDE.md -->
# Trame

DAW de bureau en Rust (Linux, macOS, Windows). Le comportement reproduit la vue Arrangement d'Ableton Live 12. L'interface est originale.

## Documents

- `docs/plan.md` : phases, critères d'acceptation, avancement. À lire au début de chaque session.
- `docs/architecture.md` : stack, licences, threads, modèle de données, pièges connus.
- `docs/design-ui.md` : mise en page, thème, composants.
- `docs/spec/` : comportement attendu, un fichier par domaine. Lire seulement ceux que la phase cite.
- `docs/decisions/` : décisions prises en route.

## Commandes

- `cargo run --release -p trame-app`
- `cargo xtask check` : format, clippy sans avertissement, tests, licences
- `cargo xtask snap` : régénère les captures d'interface et liste celles qui changent
- `cargo run --release -p trame-cli -- render projet.trame sortie.wav`
- `cargo run --release -p trame-cli -- plugins --smoke`

## Règles non négociables

1. Thread audio : aucune allocation ni libération, aucun verrou bloquant, aucun appel système, aucun log, aucun panic. En debug, `assert_no_alloc` entoure le callback.
2. L'interface ne touche jamais l'état du moteur. Elle modifie le document, qui est compilé en plan de rendu.
3. Toute modification du document passe par l'historique et s'annule.
4. Les positions musicales sont des `Ticks` entiers. Aucune position en `f64` dans le document.
5. `unsafe` seulement dans `trame-plugins` et dans les modules SIMD, avec un commentaire `SAFETY`.
6. Un bug audio se corrige en commençant par un test de rendu hors ligne qui échoue.
7. Un raccourci clavier n'existe que dans la table `keymap`, jamais dans un widget.
8. Une couleur, une taille ou un espacement vient du thème, jamais d'une valeur écrite dans un widget.
9. Le comportement attendu est dans `docs/spec/`. En cas de doute, lire le manuel de Live 12 ou demander.

<!-- FILE: docs/plan.md -->
# Plan

Mets ce tableau à jour à la fin de chaque session : état, dernier commit, reste à faire.

| Phase | Contenu | État |
|---|---|---|
| 0 | Socle et preuves de risque | à faire |
| 1 | Moteur, transport, rendu hors ligne | à faire |
| 2 | Arrangement et clips audio | à faire |
| 3 | Mixer, routing, compensation de latence | à faire |
| 4 | Plugins VST3 et VST2 | à faire |
| 5 | MIDI | à faire |
| 6 | Automation | à faire |
| 7 | Enregistrement et comping | à faire |
| 8 | Warp | à faire |
| 9 | Devices natifs et racks | à faire |
| 10 | Navigateur, projets, export | à faire |
| 11 | Finitions et distribution | à faire |

Une phase est finie quand tous ses critères sont vérifiés par un test automatique, sauf mention « à la main ».

## Phase 0 : socle et preuves de risque

À lire : `architecture.md`, `design-ui.md`.

À livrer : le workspace, `cargo xtask`, la CI (compilation et tests sous Ubuntu, macOS et Windows, bancs de plugins et captures sous Ubuntu), et trois prototypes jetables dans `spikes/`. Chacun se conclut par une note dans `docs/decisions/`.

1. `spikes/plugins` : scan dans un processus séparé, chargement, traitement, ouverture d'un éditeur pendant que le son tourne.
2. `spikes/canvas` : 50 pistes × 60 clips avec formes d'onde, zoom et défilement au trackpad, PNG généré sans écran.
3. `spikes/audio` : entrée vers sortie en temps réel, latence aller-retour mesurée.

Critères :

- Sous Ubuntu, au moins 41 des 43 classes VST3 de référence et 39 des 39 VST2 passent (voir « Banc d'essai » dans `architecture.md`).
- Le prototype de canevas tient le budget d'image de `architecture.md`.
- Dix minutes de lecture à 128 échantillons sans coupure, à la main sur ma machine.

## Phase 1 : moteur, transport, rendu hors ligne

À lire : `spec/01`, `spec/02`.

À livrer : callback audio, plan de rendu, carte de tempo, transport complet, métronome, vumètres, barre de contrôle, réglages audio, `trame-cli render`.

Critères :

- 120 BPM, 4/4, 48 kHz : une impulsion placée en 5.1.1 sort à l'échantillon 384 000 exactement.
- Rampe de tempo linéaire de 120 à 60 BPM entre 1.1.1 et 5.1.1 : 5.1.1 tombe à 11,0904 s, soit l'échantillon 532 337 (± 1).
- Deux rendus du même projet sont identiques au bit près. Des blocs de 64, 128, 512 et 2 048 échantillons donnent le même résultat à 1e-6 près.
- Changer de périphérique, de fréquence ou de taille de buffer pendant la lecture ne fait pas planter.

## Phase 2 : arrangement et clips audio

À lire : `spec/01`, `spec/03`, `spec/04` (sections 1 à 3), `spec/12`.

À livrer : pistes, import, formes d'onde, toutes les opérations d'édition de l'arrangement, fondus, historique, sauvegarde et chargement. Warp désactivé et mode Re-Pitch seulement.

Critères :

- Clip non warpé à la fréquence du projet, fader à 0 dB : le rendu est identique à la source (erreur sous −140 dBFS).
- Couper un clip en 100 morceaux sans fondus ne change pas le rendu.
- Tests par propriétés : après une suite aléatoire d'éditions, aucun chevauchement dans une lane, N annulations rendent le document initial, N rétablissements rendent le document final.
- Sauver, recharger, sauver : les deux fichiers sont identiques.
- Budget d'image tenu pendant un zoom continu.

## Phase 3 : mixer, routing, compensation de latence

À lire : `spec/07`.

À livrer : mixer, sends et returns, groupes, solo, arm, choix d'entrée et de sortie, points de prise Pre FX, Post FX et Post Mixer, parallélisme par piste, compensation de latence.

Critères :

- Deux pistes identiques, l'une en polarité inversée et passant par un device de test qui retarde de 480 échantillons et déclare cette latence : la somme est sous −120 dBFS. Même résultat à travers un return et un groupe. Le signal d'un side-chain arrive aligné à l'échantillon près.
- Les règles de solo, de send pré et post et de sommation mono sont couvertes par des tests.
- Un cycle de routing est refusé dans l'interface, jamais découvert par le moteur.

## Phase 4 : plugins VST3 et VST2

À lire : `spec/08` (sections 1 et 2), `spec/09`.

À livrer : scan, Vue Device, fenêtres de plugins, paramètres, états, presets `.vstpreset`, side-chain, sorties multiples, plugin manquant.

Critères :

- `trame-cli plugins --smoke` charge tous les plugins de référence, traite l'audio sans NaN et restaure l'état. Les exceptions sont listées avec leur cause.
- Un plugin qui plante pendant le scan est mis de côté sans toucher l'application.
- Ouvrir et fermer 100 fois un éditeur pendant la lecture ne coupe pas le son (à la main sur macOS et Windows).
- Un projet avec dix plugins se recharge à l'identique : rendu sous −120 dBFS d'écart pour les plugins déterministes.

## Phase 5 : MIDI

À lire : `spec/05`, `spec/10` (section 3).

À livrer : clips MIDI, éditeur de notes, lanes de vélocité et de probabilité, entrées et sorties MIDI, enregistrement, clavier d'ordinateur, import et export `.mid`.

Critères :

- Un instrument de test qui émet une impulsion par note prouve que chaque note tombe à l'échantillon près, y compris au passage de boucle.
- Aucune note bloquée après un stop, un saut, une suppression ou une désactivation.
- Un clip de 10 000 notes reste fluide.
- Importer puis exporter un `.mid` conserve notes, vélocités, tempo et signatures.

## Phase 6 : automation

À lire : `spec/06`.

À livrer : lanes, édition d'enveloppes, mode Dessin, formes, enregistrement, suspension et réactivation, enveloppes de clip.

Critères :

- Une rampe de volume correspond à la courbe théorique à 0,01 dB près.
- Déplacer un clip emporte son automation, sauf si les enveloppes sont verrouillées.
- Bouger un paramètre automatisé suspend son automation, la réactivation la rétablit.
- L'automation d'un paramètre VST3 est envoyée avec son décalage dans le bloc.

## Phase 7 : enregistrement et comping

À lire : `spec/10`.

À livrer : enregistrement audio, décompte, punch, boucle, monitoring, Capture MIDI, take lanes et comping.

Critères :

- Avec un périphérique simulé qui renvoie la sortie sur l'entrée en déclarant ses latences, une impulsion enregistrée retombe à l'échantillon près sur l'originale.
- Quatre passes en boucle créent quatre take lanes.
- Tuer l'application pendant un enregistrement ne perd pas plus d'une seconde de son.

## Phase 8 : warp

À lire : `spec/04`.

À livrer : détection des transitoires et du tempo, auto-warp, marqueurs, les six modes, quantification audio, tempo maître.

Critères, avec une boucle à 120 BPM jouée à 90 BPM sauf pour le dernier :

- Beats, Preserve Transients : chaque transitoire à 1 ms près de sa position théorique.
- Re-Pitch : la hauteur baisse de 498 cents.
- Complex : hauteur exacte à 1 cent près sans transposition, à 10 cents près avec.
- Après une automation de tempo, le clip est encore calé à 1 ms près.
- Auto-warp sur 50 boucles synthétiques de 70 à 170 BPM : tempo trouvé à 0,1 BPM près dans 90 % des cas.

## Phase 9 : devices natifs et racks

À lire : `spec/08`.

À livrer : devices de priorité 1, racks, macros, Drum Rack, découpe d'un clip en tranches. La priorité 2 vient seulement si je la demande.

Critères :

- Réponse mesurée de l'EQ à 0,1 dB de la théorie. Courbe statique du compresseur à 0,2 dB près.
- Zones de touches, de vélocité et de chaînes, choke groups et macros couverts par des tests.
- Aucun paramètre ne produit de clic audible quand on le balaie (spectre vérifié sur une sinusoïde).

## Phase 10 : navigateur, projets, export

À lire : `spec/11`.

À livrer : navigateur et index, dossiers de projet, fichiers manquants, modèles, freeze, bounce, export.

Critères :

- Recherche sous 50 ms sur un index de 50 000 fichiers.
- « Collect All and Save » puis déplacement du dossier : aucun fichier manquant à l'ouverture.
- Geler puis dégeler rend le document initial. Aplatir donne un rendu sous −120 dBFS d'écart.
- L'export et la lecture enregistrée sont identiques, hors dither.

## Phase 11 : finitions et distribution

À livrer : thème clair, mappage MIDI et clavier, MIDI Tools, grooves, édition de pistes liées, réglages complets, accessibilité, installeurs (`cargo-packager` : dmg signé, installeur Windows, AppImage et deb), une heure de lecture sans coupure sur un gros projet.

<!-- FILE: docs/architecture.md -->
# Architecture

## Stack

Ce jeu de versions se résout et compile d'un bloc avec Rust 1.97 sous Ubuntu 24.04 (vérifié le 22/12/2026). egui 0.38 demande au moins Rust 1.95.

| Besoin | Crates | À savoir |
|---|---|---|
| Interface | `eframe` 0.38, `egui_extras` 0.38, `egui-phosphor` 0.15 | Rendu `wgpu`. Utilise le `wgpu` réexporté par `eframe` (version 30), sans ajouter `wgpu` 31 |
| Captures d'interface | `egui_kittest` 0.38 (`wgpu`, `snapshot`) | Marche sans écran ni GPU avec le paquet `mesa-vulkan-drivers` |
| Audio | `cpal` 0.18 | WASAPI, CoreAudio, ALSA. Options `asio`, `jack`, `pipewire`, `realtime-dbus`. L'entrée et la sortie sont deux flux séparés, à relier par un anneau |
| MIDI | `midir` 0.11, `midly` 0.5 | Ports et fichiers `.mid` |
| Décodage | `symphonia` 0.6 | `mp3`, `aac`, `isomp4`, `alac` et `aiff` ne sont pas dans les options par défaut |
| WAV, conversion, FFT | `hound` 3.5, `rubato` 5, `realfft` 3.5 | |
| Warp Complex | `signalsmith-stretch` 0.1 | MIT. Pas de Rubber Band : GPL ou licence commerciale |
| VST3 | `vst3-host` 0.12, `default-features = false`, option `process-isolation` | MIT, aucun SDK à installer |
| VST2 | `vst` 0.4, copiée dans le dépôt et corrigée | Option de compilation `vst2` |
| Temps réel | `rtrb` 0.4, `arc-swap` 1.9, `basedrop` 0.1, `triple_buffer` 9, `assert_no_alloc` 1.1, `no_denormals` 0.3, `audio_thread_priority` 0.38 | |
| Données | `serde`, `serde_json`, `zstd`, `rusqlite` 0.44 (`bundled`), `notify` 9, `rfd` 0.18, `directories` 6 | |
| Mesure et tests | `ebur128` 0.1, `proptest`, `criterion`, `cargo-deny` | |

Paquets Ubuntu : `libasound2-dev libclang-dev libxkbcommon-dev libwayland-dev libxcb1-dev libdbus-1-dev libjack-jackd2-dev libpipewire-0.3-dev`.

egui est retenu parce qu'un DAW est surtout fait de canevas sur mesure avec des gestes complexes, que le mode immédiat rend simples, et parce que ses captures sans écran te permettent de contrôler ton propre travail.

## Licences

- **VST3** : le SDK est sous licence MIT depuis la version 3.8. « VST » reste une marque de Steinberg, avec ses règles d'usage.
- **VST2** : Steinberg ne délivre plus de licence. L'option `vst2` est désactivée par défaut et ne part jamais dans un binaire distribué sans mon accord explicite.
- **ASIO** : GPLv3 ou licence propriétaire Steinberg. Option `asio` désactivée par défaut, même règle.
- `cargo deny` autorise MIT, Apache-2.0, BSD, ISC, Zlib, BSL-1.0, CC0-1.0, Unlicense, Unicode-3.0 et MPL-2.0. Toute la stack ci-dessus y tient sous Linux.

## Banc d'essai déjà réalisé

Mesures du 22/12/2026, Ubuntu 24.04, deux cœurs, sans GPU. Elles servent de référence pour la phase 0.

Plugins de test : `apt install dragonfly-reverb-vst3 dpf-plugins-vst3 zam-plugins lsp-plugins-vst3 dpf-plugins-vst zynaddsubfx-vst` (ajoute `-t noble-backports` si apt refuse `lsp-plugins-vst3`).

- **VST3**, `vst3-host` 0.12.0 : 37 bundles scannés en 1,5 s dans des processus séparés. Sur 43 classes essayées (dont 7 des 178 de LSP), 41 se chargent, traitent l'audio et restaurent leur état. Un éditeur s'ouvre et s'affiche sous X11.
- Bons cas de test : `AmplitudeImposer` (muet si son side-chain est muet), `3BandSplitter` (trois sorties distinctes), `ZaMaximX2` (annonce 480 échantillons de latence).
- Deux échecs : `ZamAutoSat` est refusé au chargement (la synchronisation initiale du contrôleur renvoie une erreur), `ProM` refuse de restaurer son propre état. Un hôte tolérant journalise l'erreur et continue.
- **VST2**, `vst` 0.4.0 : 0 plugin sur 39 en l'état, 39 sur 39 après la correction n° 1 ci-dessous.
- **egui** : 50 pistes × 60 clips, 616 000 sommets recalculés à chaque image, 9,5 ms de CPU en release. 30 × 40 : 3,9 ms. Il faut donc mettre les formes d'onde en cache.
- **`signalsmith-stretch`** : 0 cent d'écart en étirement seul, 4,5 cents à +3 demi-tons.
- **Pas encore testé** : macOS, Windows, ASIO, un vrai périphérique audio.

## Workspace

| Crate | Rôle |
|---|---|
| `trame-core` | Document, temps musical, édition, historique. Ni thread ni entrée-sortie, `forbid(unsafe_code)` |
| `trame-dsp` | Warp, devices natifs, mesures |
| `trame-engine` | Plan de rendu, transport, ordonnancement, compensation, rendu hors ligne |
| `trame-plugins` | Trait commun, VST3, VST2, catalogue |
| `trame-probe` | Binaire de scan, lancé une fois par plugin |
| `trame-io` | Périphériques audio et MIDI, décodage, lecture disque, analyse, crêtes |
| `trame-project` | Format de projet, migrations, dossiers, sauvegardes |
| `trame-ui` | Thème, widgets, vues |
| `trame-app` | Application |
| `trame-cli` | Rendu et bancs d'essai sans interface |

## Threads

| Thread | Rôle |
|---|---|
| Interface | egui, document, historique, éditeurs de plugins, appels au contrôleur VST. Ne bloque jamais plus de 8 ms |
| Audio | Callback cpal : lit les commandes, avance le transport, exécute le plan |
| Audio, renforts | Threads temps réel, une tâche par chaîne de piste |
| Disque | Lecture anticipée, écriture des enregistrements |
| Fond | Décodage, crêtes, transitoires, tempo, export, sauvegarde |

De l'interface vers l'audio : une file `rtrb` pour les commandes, un échange atomique pour le plan. De l'audio vers l'interface : `triple_buffer` pour la position et les vumètres, une file pour les événements.

## Document et historique

```rust
pub struct Project {
    pub tracks: Vec<Arc<Track>>,      // ordre d'affichage
    pub returns: Vec<Arc<Track>>,     // 12 au maximum
    pub main: Arc<Track>,
    pub signatures: Vec<SignatureChange>,
    pub locators: Vec<Locator>,
    pub loop_brace: TickRange,
    pub assets: AssetTable,           // fichiers audio référencés
}

pub struct Track {
    pub id: TrackId,
    pub kind: TrackKind,              // Audio, Midi, Group, Return, Main
    pub parent: Option<TrackId>,      // groupe
    pub io: Routing,
    pub mixer: Mixer,
    pub chain: Vec<Arc<Device>>,
    pub main_lane: Lane,              // placements triés, sans chevauchement
    pub takes: Vec<TakeLane>,
    pub automation: BTreeMap<ParamId, Arc<Envelope>>,
}

pub struct Placement {
    pub id: PlacementId,
    pub start: Ticks,
    pub len: Ticks,
    pub clip: Arc<Clip>,              // contenu, marqueurs, boucle, warp, enveloppes
    pub fades: Fades,
}
```

- Un `Clip` ignore sa position dans l'arrangement. Une future Session View pourra donc placer le même type dans des slots.
- L'historique est une pile d'`Arc<Project>` avec un libellé et la sélection. Le partage structurel rend la copie peu coûteuse et évite d'écrire une opération inverse par commande.
- Un geste continu (glisser un fader) forme une seule étape. Le zoom et le défilement ne s'annulent pas.

## Temps musical

- `Ticks(i64)`, 983 040 par noire (2¹⁶ × 15) : divisions binaires, triolets et quintolets exacts, et environ 41 ticks par échantillon à 120 BPM et 48 kHz.
- Entre deux points d'automation, le tempo varie linéairement en fonction des temps musicaux. Pour passer de `b0` à `b1` BPM en `n` noires : `t = 60 · n / (b1 − b0) · ln(b1 / b0)` secondes, avec le cas `b1 = b0` à part.
- Segments courbes : subdivise jusqu'à une erreur inférieure à un échantillon.

## Plan de rendu

- Chaque modification du document compile un `RenderPlan` immuable : ordre des pistes par dépendances, événements indexés, automation, retards. Il est publié par échange atomique, l'ancien est libéré hors du thread audio.
- L'état DSP (plugins, voix, lignes à retard) vit dans des nœuds à identité stable, gardés d'un plan au suivant. Déplacer un clip pendant la lecture ne coupe pas une réverbération et ne réinitialise pas un plugin.
- Faders, macros et paramètres passent par la file de commandes, lissés sur 5 ms, sans recompiler le plan.
- Le bloc est découpé aux points de boucle, de punch et de changement de plan. Un saut qui coupe un son applique un fondu très court.
- Chaînes en `f32`, sommes en `f64`, dénormaux désactivés sur tous les threads audio.

## Lecture audio et warp

- `WarpMap` : suite strictement croissante de couples (seconde du fichier, temps musical), linéaire entre deux marqueurs, prolongée par le tempo du premier et du dernier segment. Vitesse locale = secondes du fichier par noire × BPM du projet / 60.
- Tous les modes implémentent le même trait : préparer, se positionner, traiter avec une vitesse et une transposition, déclarer sa latence.
- `signalsmith-stretch` a 2 880 échantillons de latence en entrée et autant en sortie à 48 kHz. Appelle `seek` avec le son qui précède le clip pour que l'attaque tombe juste.
- Un fichier compressé est décodé une seule fois dans un cache WAV `f32`. Moins de 10 s : en mémoire. Au-delà : lecture anticipée, y compris pour le début des clips à venir et le retour de boucle.

## Compensation de latence

- Calcule la latence cumulée de chaque nœud et aligne les signaux à chaque point de somme : groupe, return, Main, side-chain, MIDI envoyé à une autre piste.
- L'automation d'un device est lue à la position compensée de ce device. Le curseur de lecture et le métronome aussi.
- Un plugin qui change de latence déclenche une recompilation du plan, pas un arrêt.

## Hébergement de plugins

Un trait `PluginInstance` commun : bus, traitement, événements, paramètres, état, latence, éditeur. Le reste du code ignore le format.

Pièges de `vst3-host` :

- Le `Plugin` appartient au thread audio. L'interface passe par `Plugin::control_link()` : éditeur, état, notifications. Crée les fenêtres avec `PluginWindow::with_link`, qui évite de prendre le verrou du plugin.
- Appelle `link.service()` à chaque image. Sous Linux, tant qu'un éditeur est ouvert, appelle aussi `link.service_run_loop()` et `PluginWindow::service_platform_events()`, et garde l'interface éveillée avec `request_repaint_after(16 ms)`. Sinon l'éditeur se fige.
- Utilise `create_bus_audio_buffers` et `process_bus_audio`. Active les bus de side-chain avec `set_bus_active` avant `start_processing`.
- Appelle `reserve_output_parameters` avant de démarrer, sinon `process` peut allouer. Appelle au même moment `capture_parameter_edits`, qui date dans le bloc les gestes faits dans l'éditeur du plugin.
- Le scan sûr lance un binaire `vst3-host-probe` placé à côté de l'exécutable. Il n'est pas compilé quand la crate est une dépendance : déclare un binaire de ce nom dans `trame-probe`, qui appelle `get_detailed_plugin_info` et écrit le JSON sur la sortie standard. Même principe pour `vst3-host-helper` si tu actives l'isolation.
- Sous Linux, les éditeurs sont en X11 seulement. Sous Wayland, leurs fenêtres passent par XWayland.
- Exception : sous Windows, l'ouverture prend quand même ce verrou. Le thread audio utilise `try_lock` et rend un bloc de silence s'il échoue.

Corrections à faire dans la copie de `vst` 0.4 :

1. Elle ne cherche que le symbole `VSTPluginMain`. Ajoute `main_macho` (macOS) puis `main`.
2. Chaque rappel du plugin prend un `Mutex`, même depuis le thread audio. Remplace-le par un état partagé atomique.
3. Elle n'envoie jamais `effEditIdle`. Envoie-le 30 fois par seconde tant que l'éditeur est ouvert.
4. Elle ignore `SizeWindow`, `IOChanged`, `UpdateDisplay`, `GetSampleRate` et répond toujours non à `CanDo`.
5. L'instanciation passe par un pointeur global : sérialise les chargements.

Règles communes :

- Un fichier peut contenir plusieurs plugins (178 pour LSP). Liste-les tous.
- Un projet identifie un plugin par format, identifiant unique, nom et éditeur, jamais par son chemin.
- 64 bits seulement. Sur Apple Silicon, l'application arm64 ne charge que des plugins arm64.
- macOS : l'application signée a besoin de l'autorisation `com.apple.security.cs.disable-library-validation` pour charger des plugins tiers, et d'un texte d'usage du micro.

## Format de projet

- `.trame` : JSON compressé en zstd, avec `schema_version` et des migrations testées. États de plugins en base64.
- Écriture atomique : fichier temporaire puis renommage. Les dix versions précédentes vont dans `Backup/`.
- Un fichier de récupération est écrit en arrière-plan après chaque série d'éditions. Après un plantage, l'application propose de le rouvrir.

## Budgets

| Mesure | Cible |
|---|---|
| CPU par image, 50 pistes × 60 clips visibles, 2560 × 1440, release, 95e centile | 6 ms |
| CPU à l'arrêt, fenêtre visible | aucun redessin sans événement |
| Démarrage hors scan | 2 s |
| 32 pistes, 64 devices natifs, buffer 128 à 48 kHz, 4 cœurs | 50 % de charge audio |

<!-- FILE: docs/design-ui.md -->
# Interface

Le principe : la carte de Live, avec un autre dessin. Un habitué doit savoir où regarder dès la première seconde. Ce qui change est la lisibilité, la hiérarchie et la fluidité.

## Mise en page

```
┌ Barre de contrôle : tempo · signature · métronome │ position · lecture · stop · rec │ boucle · punch │ modes · CPU ┐
├──────────────┬─────────────────────────────────────────────────────────────┬───────────────────────────────────────┤
│ Navigateur   │ Vue d'ensemble                                              │ En-têtes de pistes, à droite          │
│              ├─────────────────────────────────────────────────────────────┤ comme dans Live                       │
│ recherche    │ Règle des temps · signatures · zone de scrub et locators    │                                       │
│ filtres      ├─────────────────────────────────────────────────────────────┤ nom · activateur · solo · arm         │
│ catégories   │ Pistes : clips, take lanes, lanes d'automation              │ volume · pan · sends · entrées        │
│ lieux        │                                                             │ et sorties · vumètre                  │
│ résultats    ├─────────────────────────────────────────────────────────────┤                                       │
│ pré-écoute   │ Returns, puis Main, fixés en bas                            │                                       │
│              ├─────────────────────────────────────────────────────────────┤                                       │
│              │ Règle en minutes et secondes                                │                                       │
│              ├─────────────────────────────────────────────────────────────┴───────────────────────────────────────┤
│              │ Mixer (repliable)                                                                                   │
├──────────────┼─────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ Vue Info     │ Vue Clip et Vue Device, repliables, affichables ensemble                                            │
├──────────────┴─────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ Barre d'état : valeur survolée · tâches de fond                                       bascules Clip, Device, Mixer │
└────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┘
```

Tous les panneaux se redimensionnent à la souris et se replient. Leur état est enregistré dans le projet.

## Ce qui est plus moderne que Live

- Les en-têtes de pistes montrent peu quand la piste est basse (nom, activateur, solo, arm) et davantage à mesure qu'elle grandit.
- Les formes d'onde ont deux tons, crête et RMS, et restent nettes à tous les zooms.
- Zoom et défilement continus au trackpad, avec pincement, centrés sur le pointeur.
- Le navigateur part de la recherche, avec des filtres par étiquettes et une forme d'onde de pré-écoute.
- Une palette de commandes (`Ctrl/Cmd+Shift+P`) cherche dans toutes les actions et affiche leur raccourci.
- Chaque infobulle affiche le raccourci de l'action.
- L'interface se met à l'échelle de 75 à 200 %.

## Thème

Deux thèmes, sombre par défaut, clair en phase 11. Le décor est neutre parce que la couleur appartient aux pistes et aux clips.

| Jeton | Sombre | Clair | Usage |
|---|---|---|---|
| `window` | `#17181B` | `#E6E7E9` | Fond |
| `lane` | `#111215` | `#F7F7F8` | Lanes, éditeurs |
| `panel` | `#1E2024` | `#EFF0F2` | Panneaux |
| `raised` | `#292C31` | `#FFFFFF` | Devices, menus |
| `text` | `#ECEDEF` | `#1B1D21` | Texte principal |
| `text2` | `#A9AEB6` | `#4A505A` | Texte secondaire |
| `text3` | `#8E949D` | `#5F6670` | Graduations, unités |
| `accent` | `#F2C14E` | `#8A5A00` | Sélection, bouton actif, focus |
| `play` | `#5FD38D` | `#17703D` | Lecture |
| `rec` | `#FF5D5D` | `#C02A2A` | Enregistrement, arm |
| `solo` | `#6FA8FF` | `#2459BD` | Solo |
| `automation` | `#FF8A7A` | `#B8392B` | Enveloppes |

Couleurs de pistes : 24 teintes OKLCH, luminosité 0,76, chroma 0,12, une tous les 15°. Texte sombre par-dessus.

- **Police** : Inter pour l'interface, JetBrains Mono pour les nombres, qui ne doivent pas bouger quand ils défilent. Tailles 11, 12 et 13.
- **Espacement** : multiples de 4 px. Rayon de 4 px pour les clips et boutons, 6 px pour les devices.
- **Relief** : trois niveaux de fond et des filets d'un pixel. Une ombre seulement pour ce qui flotte (menus, infobulles, éléments glissés). Ni dégradé décoratif ni halo.
- **Mouvement** : 100 ms pour ouvrir ou fermer un panneau. Rien d'animé sur le contenu musical. Un réglage coupe toutes les animations.
- **Icônes** : Phosphor. Les lettres familières restent (S pour solo).

## Composants à construire d'abord

Champ numérique, potentiomètre avec arc de valeur, fader avec vumètre, bouton bascule, menu de choix, en-tête de piste, clip, règle, lane d'enveloppe, carte de device. Chacun a ses états normal, survolé, actif, désactivé, automatisé et automation suspendue.

## Contrôle visuel

- Chaque vue et chaque composant a une capture `egui_kittest`, en échelle 1 et 2.
- Après un changement d'interface, ouvre le PNG et vérifie : textes coupés, alignements, contraste, éléments qui se chevauchent, états illisibles.
- Chaque contrôle a un nom accessible. `egui_kittest` échoue sinon.
- La CI compare les captures sous Linux seulement, toujours avec le même pilote logiciel.

<!-- FILE: docs/spec/01-fenetre.md -->
# 1. Fenêtre, focus et contrôles

## Focus

- La dernière zone cliquée reçoit le clavier. Un même raccourci dépend d'elle : `Ctrl+E` coupe un clip dans l'arrangement et des notes dans l'éditeur MIDI.
- `Alt+2` à `Alt+5`\* donnent le focus à l'arrangement, à la Vue Clip, à la Vue Device et au navigateur. `Alt+1` est la Session View dans Live : laisse-le libre.
- `Espace` pilote le transport partout, même quand une fenêtre de plugin est active, sauf dans un champ de texte.

## Champs et potentiomètres

- Glisser verticalement change la valeur. `Shift` affine.
- Cliquer puis taper une valeur, `Entrée` valide, `Échap` annule. Les flèches changent la valeur d'un pas.
- Double-clic ou `Suppr` remet la valeur par défaut.
- Clic droit : menu avec l'automation, le mappage MIDI et la valeur par défaut.
- Une pastille signale l'automation : rouge si le paramètre est automatisé, grise si l'automation est suspendue, bleue s'il est seulement modulé.

## Sélection multiple de pistes

`Ctrl/Cmd+clic` ajoute, `Shift+clic` étend. Volume, pan et activateur changent alors relativement à la valeur de chaque piste. Solo et arm s'appliquent à toutes.

## Modes temporaires

Maintenir `A` ou `B` environ 500 ms active le mode le temps de l'appui. Un appui bref le bascule.

## Clavier

- Sous Linux et Windows : `Ctrl` et `Alt`. Sous macOS : `Cmd` et `Option`, avec les exceptions notées dans `12-raccourcis.md`.
- Clavier AZERTY : tous les raccourcis à chiffre et le clavier MIDI d'ordinateur se lisent sur la touche physique (`physical_key` dans egui). Les raccourcis à lettre se lisent sur le caractère.
- Sous Windows, `AltGr` équivaut à `Ctrl+Alt` : `AltGr+E` tape « € » dans un champ de texte et ne doit pas y déclencher de raccourci.
- Sous Linux, certains gestionnaires de fenêtres interceptent `Alt+glisser`. Tous les modificateurs sont donc réglables.

## Vue Info et barre d'état

La Vue Info décrit l'élément survolé, avec des textes écrits pour Trame. La barre d'état affiche la valeur du paramètre manipulé et les tâches de fond.

## Réglages

Mêmes catégories que Live : affichage et saisie, thème, audio, tempo et MIDI, fichiers, bibliothèque, plugins, enregistrement et warp. L'onglet audio montre pilote, périphériques d'entrée et de sortie, canaux actifs, fréquence, taille de buffer, latences annoncées, compensation manuelle de l'erreur du pilote et latence totale.

<!-- FILE: docs/spec/02-transport.md -->
# 2. Transport et tempo

## Marqueur d'insertion et lecture

- Un marqueur clignotant dans la piste fixe le point de départ. Cliquer dans une piste le déplace.
- `Espace` lit depuis ce marqueur, puis arrête. `Shift+Espace` reprend là où la lecture s'est arrêtée.
- Double-clic sur Stop, ou `Home`, ramène au début.
- Les champs de position (mesures, temps, doubles-croches) se glissent, se tapent et suivent les flèches. Les modifier déplace le marqueur.
- Une note MIDI commencée avant le point de départ est jouée. L'option se désactive.

## Zone de scrub

- Cliquer lance la lecture à cet endroit. Maintenir le bouton répète une tranche.
- La taille de la tranche et l'instant du saut suivent la quantification globale : aucune, 8, 4, 2 ou 1 mesure, puis de 1/2 à 1/32 avec triolets\*.
- Si les zones de scrub permanentes sont désactivées, il faut `Shift+clic`.

## Tempo

- Deux champs, entiers et centièmes. De 20 à 999 BPM\*.
- Tap : un clic par temps, effet immédiat. En option, quatre taps en 4/4 lancent la lecture.
- L'automation de tempo vit dans la lane de Main, paramètre « Song Tempo ». Un minimum et un maximum règlent l'échelle affichée, ainsi que la plage d'un contrôleur MIDI mappé au tempo.

## Signatures rythmiques

- Numérateur à un ou deux chiffres. Dénominateur 1, 2, 4, 8 ou 16.
- Un changement se place au marqueur d'insertion, sans aimantation à la grille. La ligne des signatures est masquée tant qu'il n'y en a pas.
- Un changement placé au milieu d'une mesure crée une mesure incomplète, hachurée dans la zone de scrub. Deux commandes la corrigent sur toutes les pistes : supprimer sa durée, ou insérer du temps pour la compléter.

## Boucle

- Bascule, début et longueur dans la barre de contrôle, plus une accolade dans la règle.
- `Ctrl/Cmd+L` pose l'accolade sur la sélection et active la boucle.
- Accolade sélectionnée : `←` `→` la déplacent d'un pas de grille, `↑` `↓` de sa propre longueur. Avec `Ctrl/Cmd`, `←` `→` changent sa longueur d'un pas, `↑` `↓` la doublent ou la divisent par deux.
- Tirer un bord change le début ou la fin. Tirer le corps la déplace. Cliquer dessus sélectionne tout son contenu.

## Punch

Deux bascules. Le punch-in commence au début de la boucle, le punch-out finit à sa fin. Hors de cette plage, rien n'est enregistré.

## Métronome et décompte

- Le menu du métronome règle le décompte (aucun, 1, 2 ou 4 mesures\*), la division, le son et « seulement pendant l'enregistrement ».
- La division « Auto » suit le dénominateur. Une division qui ne tombe pas juste dans la mesure est désactivée.
- Pendant le décompte, la position s'affiche en bleu, de −2.1.1 à 1.1.1 pour deux mesures.
- Son volume est celui de la pré-écoute.

## Suivi

Le mode Follow fait défiler la vue avec la lecture. Il se met en pause quand on édite, qu'on défile horizontalement ou qu'on clique dans la règle. Il reprend après un arrêt, une relance ou un clic dans la zone de scrub.

## Locators

- « Set » pose un repère à la position de lecture ou, à l'arrêt, au marqueur d'insertion ou au début de la sélection. Il devient « Delete » quand un repère est sélectionné.
- Un clic saute au repère, avec la quantification globale. Un double-clic à l'arrêt lance la lecture.
- Repère précédent et suivant, avec le début et la fin de l'arrangement au-delà du dernier.
- Un repère se glisse, se déplace aux flèches, se renomme et peut porter une note.
- Menu : boucler jusqu'au repère suivant, faire partir le morceau d'ici.

## Autres boutons de la barre

Armement de l'automation, réactivation de l'automation, overdub MIDI, Capture MIDI, mode Dessin, clavier MIDI d'ordinateur, mappage clavier et MIDI, charge CPU, tonalité et gamme du morceau.

<!-- FILE: docs/spec/03-arrangement.md -->
# 3. Arrangement

## Navigation

- **Vue d'ensemble et règle des temps** : glisser horizontalement défile, glisser verticalement zoome. Double-clic dans la vue d'ensemble : tout afficher. Double-clic dans la règle : zoomer sur la sélection, ou tout afficher.
- `Ctrl/Cmd+molette` zoome. `Ctrl+Alt+glisser` (`Cmd+Option`) déplace la vue. `+` et `−` zooment autour de la sélection.
- `Z` zoome sur la sélection, `X` revient au zoom précédent, `H` ajuste la hauteur des pistes, `W` la largeur du morceau.
- `Alt/Option+molette` sur une piste change sa hauteur. `U` la déplie, `Alt/Option+U` les déplie toutes.
- Un curseur agrandit les formes d'onde à l'écran sans changer le gain.

## Modèle de sélection

Toute sélection est une plage de temps sur un ensemble de lanes. C'est la règle qui rend Live cohérent, applique-la partout.

- Cliquer la barre de titre d'un clip le sélectionne avec sa plage de temps.
- Glisser dans le fond ou dans le contenu d'un clip sélectionne une plage.
- `Shift+clic` et `Shift+flèches` étendent la sélection, y compris à d'autres pistes.
- `Ctrl` (Windows, Linux) ou `Option` (macOS) avec `←` `→` amène le marqueur au prochain bord de clip ou repère.
- Copier, couper, dupliquer et supprimer agissent sur la plage exacte, automation comprise, et coupent les clips à ses bords.

## Déplacer et redimensionner

- Un clip se déplace par sa barre de titre et se redimensionne par ses bords. Son contenu ne sert pas à le déplacer.
- Il s'aimante à la grille, aux bords des autres clips, aux repères et aux changements de signature.
- `Alt` (Windows, Linux) ou `Cmd` (macOS) suspend l'aimantation, ou l'active si la grille est coupée.
- `Ctrl` ou `Option` pendant le glissement copie.
- Un clip déposé sur un autre remplace la partie couverte. Il n'y a jamais de chevauchement dans une lane.
- Étendre un clip en boucle répète la boucle, avec un repère à chaque tour. Un clip audio sans boucle ne dépasse pas son fichier. Un clip MIDI s'étend dans le vide.
- `Ctrl+Shift+glisser` (`Shift+Option`) fait glisser le contenu à l'intérieur du clip. Ajouter `Alt` (`Cmd`) coupe l'aimantation.
- `Shift+glisser` un bord de clip audio warpé l'étire dans le temps.

## Édition

| Commande | Effet |
|---|---|
| Split | Coupe au marqueur, ou isole la sélection |
| Consolidate | Fusionne la sélection en un clip par piste. L'audio produit un nouveau fichier avec gain, warp, hauteur et enveloppes de clip, sans les effets ni le mixer |
| Duplicate | Copie la sélection juste après elle |
| Reverse | Inverse une sélection audio, sur un ou plusieurs clips |
| Deactivate | Rend le clip muet et grisé |
| Crop | Réduit le clip à la sélection ou à sa partie jouée |

Commandes de temps, sur toutes les pistes et avec les changements de signature : couper, coller, dupliquer et supprimer du temps, insérer du silence.

## Grille

- Adaptative au zoom ou fixe. `Ctrl/Cmd+1` resserre, `2` élargit, `3` bascule les triolets, `4` l'aimantation, `5` le mode fixe ou adaptatif.
- Le pas courant s'affiche en bas à droite, au-dessus de la règle en minutes.
- Mode adaptatif : cinq densités, de très large à très étroite\*. Mode fixe : de 8 mesures à 1/32\*.

## Fondus

- Des poignées apparaissent au survol des bords d'un clip audio, si la piste est assez haute : début ou fin du fondu, et courbure.
- Tirer une poignée au-delà du bord voisin crée un fondu enchaîné. `Ctrl+Alt+F` (`Cmd+Option+F`) en crée un sur la sélection.
- L'option « Create Fades on Clip Edges » pose 4 ms sur chaque bord et entre deux clips voisins. Supprimer un fondu revient alors à 4 ms.
- Deux fondus d'un même clip ne se chevauchent pas et ne franchissent pas la limite de boucle. Un pointillé montre cette limite.
- Un fondu appartient au clip, pas à l'automation. En mode Automation, maintenir `F` affiche les poignées.

## Pistes

- Audio, MIDI, Group, Return, Main. Les returns et Main restent en bas.
- Déposer un instrument ou un effet MIDI sous les pistes crée une piste MIDI. Un effet audio crée une piste audio.
- Un groupe se replie et montre alors un résumé des clips qu'il contient. Il a son mixer et sa chaîne de devices.
- Le nom suit le premier contenu déposé tant qu'il n'a pas été changé. Un `#` dans le nom affiche le numéro de la piste\*.
- `0` désactive la piste sélectionnée.

## Pistes liées (phase 11)

Des pistes liées partagent déplacement, taille, sélection, commandes de temps, coupe, consolidation, fondus, arm et take lanes. Une piste n'appartient qu'à un seul lien.

<!-- FILE: docs/spec/04-audio-warp.md -->
# 4. Clips audio et warp

## 1. Import

- Formats : WAV, AIFF, FLAC, MP3, AAC, ALAC, Ogg Vorbis. Par glisser-déposer depuis le navigateur ou le système.
- Le fichier est analysé une fois (crêtes, transitoires, tempo). Le résultat est gardé dans un fichier d'analyse à côté de l'original ou dans le cache.
- Le clip apparaît tout de suite. L'édition et la lecture attendent la fin de l'analyse.

## 2. Vue Clip, panneau audio

- Nom, couleur, activateur. Le clip prend par défaut le nom du fichier et la couleur de la piste. Le renommer ne renomme pas le fichier.
- Début, fin, boucle, position et longueur de boucle, avec boutons « Set » à la position de lecture.
- La lecture part toujours du marqueur de début, même hors de la boucle : un clip peut jouer une introduction puis boucler.
- Warp actif : positions en mesures et temps. Warp inactif : en minutes et secondes, et la boucle est indisponible.
- Gain jusqu'à +24 dB\*, transposition ± 48 demi-tons\*, ajustement fin ± 50 cents\*.
- Inverser, rogner, remplacer le fichier (les marqueurs sont gardés seulement si la longueur est identique), enregistrer les réglages par défaut du fichier.
- Haute qualité (interpolation) et RAM (fichier entier en mémoire).
- Plusieurs clips sélectionnés : les champs communs s'éditent ensemble, les valeurs différentes s'affichent en plage.

## 3. Éditeur d'échantillon

- Glisser verticalement dans la règle zoome, horizontalement défile. Sélectionner une plage dans l'arrangement zoome aussi la Vue Clip dessus.
- Mêmes règles que l'arrangement pour la boucle, le suivi et le scrub.

## 4. Règles de warp à l'import

- **Court ou long** : le manuel ne donne pas de seuil. Choix de Trame : long au-delà de 30 s, réglable.
- **Courts**, réglage « Auto » par défaut : un son isolé reste non warpé. Une boucle est supposée durer 1, 2, 4, 8 ou 16 mesures. Choisis la durée qui donne un tempo plausible, au plus près de celui du projet, et pose un marqueur au début et un à la fin.
- Autres réglages : one-shot sans warp, one-shot warpé, boucle warpée.
- **Longs**, auto-warp actif par défaut : suivi du tempo avec un marqueur au premier temps de chaque mesure. Si l'option est coupée, import sans warp.
- Boutons ×2 et ÷2 pour corriger un tempo estimé au double ou à la moitié. Le champ BPM accepte une valeur exacte.

## 5. Marqueurs

- Les transitoires détectés sont de petits repères gris. Les survoler propose un pseudo-marqueur, que le double-clic ou le glissement transforme en vrai marqueur.
- Double-clic dans la moitié haute, ou `Ctrl/Cmd+I`, crée un marqueur. Sur une sélection, `Ctrl/Cmd+I` en crée sur chaque transitoire.
- Déplacer un marqueur étire le son entre ses deux voisins. S'il n'y en a aucun après lui, c'est le tempo du clip qui change.
- `Ctrl/Cmd` en créant un marqueur en ajoute aussi sur les transitoires voisins, pour les protéger.
- `Shift+glisser` déplace la forme d'onde sous le marqueur. `Ctrl/Cmd+clic` en sélectionne plusieurs.
- Double-clic ou `Suppr` l'efface. `Ctrl/Cmd+Shift+I` ajoute un transitoire.
- Un changement sur un clip s'applique aux autres clips sélectionnés de même longueur.

Menu contextuel : warper à partir d'ici, à partir d'ici avec le tempo du projet comme départ, à partir d'ici sans variation, à partir d'ici au BPM du projet, fixer 1.1.1 ici, warper la sélection comme une boucle de N mesures. Ces commandes ne touchent jamais les marqueurs à gauche.

## 6. Modes

| Mode | Pour | Principe | Paramètres |
|---|---|---|---|
| Beats | Percussions, boucles rythmiques | Découpe aux transitoires, chaque tranche jouée à vitesse normale | Preserve : transitoires ou division fixe. Remplissage : aucun, en avant, aller-retour. Enveloppe 0 à 100 |
| Tones | Voix, basse, instrument seul | Grains calés sur la hauteur | Taille de grain |
| Texture | Nappes, bruits | Grains de taille fixe | Taille de grain, fluctuation |
| Re-Pitch | Effet platine | La hauteur suit la vitesse | Transposition désactivée |
| Complex | Morceaux entiers | Spectral | aucun |
| Complex Pro | Idem, plus soigné | Spectral avec formants | Formants, enveloppe (128 par défaut) |

- En mode Beats, quand une tranche est trop courte pour l'espace à remplir, elle est suivie de silence, bouclée depuis un passage par zéro vers son milieu, ou jouée en aller-retour depuis ce point. L'enveloppe à 100 ne fait aucun fondu, une valeur basse raccourcit chaque tranche.
- Complex utilise `signalsmith-stretch`, Complex Pro y ajoute la correction de formants.
- Mode par défaut : Beats.

## 7. Quantification et tempo maître

- `Ctrl/Cmd+U` amène chaque transitoire sur la grille. Une quantité en pourcentage permet un résultat partiel.
- Bascule Lead et Follow : un clip en Lead joue sans warp et impose son tempo au morceau. L'automation de tempo est alors générée et en lecture seule. Si plusieurs clips Lead jouent, celui de la piste la plus basse l'emporte.

<!-- FILE: docs/spec/05-midi.md -->
# 5. MIDI

## Éditeur de notes

- Grille avec règle des temps en haut et clavier à gauche. Sur un Drum Rack, le clavier affiche les pads.
- Sous la grille : lanes de vélocité (visible par défaut), de probabilité et de vélocité de relâchement, redimensionnables.
- Glisser verticalement dans la règle zoome le temps. Glisser horizontalement sur le clavier change la hauteur des touches. `Alt/Option+molette` zoome aussi en hauteur.
- `Page préc./suiv.` défile d'une octave. `Z` zoome sur la sélection, `X` sur tout le clip.
- `Ctrl+Alt+E` (`Cmd+Option+E`) agrandit la Vue Clip au maximum.

## Créer un clip

Double-clic sur une piste MIDI, ou `Ctrl/Cmd+Shift+M` sur une sélection. Un clip MIDI est en boucle par défaut.

## Ajouter et supprimer des notes

- Mode normal : double-clic pour ajouter ou supprimer.
- Mode Dessin (`B`) : glisser ajoute des notes, cliquer une note l'efface. Une option verrouille la hauteur pendant le dessin.
- La pré-écoute joue les notes ajoutées, déplacées ou cliquées sur le clavier. Elle s'applique à toutes les pistes MIDI.
- Une note posée sur le début d'une autre la remplace. Posée sur sa fin, elle la raccourcit.

## Sélectionner

- Glisser dans le fond sélectionne une plage de temps et les notes entièrement incluses. `Entrée` bascule entre la plage et les notes.
- `Shift+clic` ajoute ou retire. `Shift+clic` sur le clavier prend toute une hauteur.
- `Ctrl` ou `Option` avec les flèches passe à la note la plus proche.
- `Ctrl/Cmd+Shift+A` inverse la sélection.
- Filtre « Find and Select » combinable : hauteur, temps, probabilité, état, une note sur N, durée, gamme, vélocité.

## Déplacer et transformer

- Flèches : `←` `→` d'un pas de grille, `↑` `↓` d'un demi-ton, `Shift+↑` `↓` d'une octave. `Alt` (`Cmd`) ignore la grille.
- Une note garde son décalage par rapport à la grille quand elle s'aimante, pour préserver le jeu.
- `Ctrl` ou `Option` en glissant copie. Tirer un bord change la durée, `Shift+←` `→` aussi.
- `0` désactive une note, qui reste visible en gris.
- `Ctrl/Cmd+E` coupe à l'insertion sans sélection, ou hache les notes sélectionnées à la grille. Maintenir `E` et tracer une ligne coupe à la souris.
- `Ctrl/Cmd+J` joint les notes de même hauteur. `Ctrl+Alt+J` (`Cmd+Option+J`) les étend à la plage.
- Des poignées d'étirement encadrent une sélection. Elles peuvent se croiser, ce qui inverse l'ordre des notes.

## Panneau hauteur et temps

Transposer (en degrés si une gamme est active), ajuster à la gamme, inverser, ajouter un intervalle, étirer, ×2, ÷2, durée fixe, humaniser, renverser, legato. Sans sélection, tout le clip est concerné.

## Vélocité et probabilité

- La vélocité se lit à la saturation de la note. Tirer son marqueur la change. `Alt` (`Cmd`) en glissant la note aussi.
- En mode Dessin, on trace les valeurs. `Alt/Option` donne une ligne droite.
- Rampe entre deux valeurs, tirage aléatoire autour de la valeur, déviation par note tirée à chaque lecture.
- Probabilité de 0 à 100 %. Une note sous 100 % porte un petit triangle.
- Groupes de notes : tout jouer ensemble, ou une seule note tirée au sort. `Ctrl/Cmd+G` groupe.

## Quantifier

`Ctrl/Cmd+U` applique les derniers réglages, `Ctrl/Cmd+Shift+U` les ouvre : division, début, fin ou les deux, quantité.

## Gammes

- Chaque clip a une tonique et une gamme, activables. La barre de contrôle porte celles du morceau, reprises par les nouveaux clips\*.
- `F` replie sur les notes utilisées, `G` sur la gamme, `K` surligne la gamme. `F` et `K` valent pour tous les clips du projet.

## Plusieurs clips

- Jusqu'à huit pistes sélectionnées s'éditent ensemble. Une barre de boucle par clip s'affiche au-dessus de la grille.
- Mode Focus (`N`) : seul le clip actif est modifiable, les autres sont gris.

## Rogner et temps

`Ctrl/Cmd+Shift+J` rogne. Dupliquer, supprimer et insérer du temps agissent dans le clip sans toucher à ses marqueurs. `Ctrl/Cmd+D` sur l'accolade double la boucle avec son contenu.

## MIDI Tools (phase 11)

- Transformer : arpège, hachage, connexion, glissando, LFO, ornements, quantification, recombinaison, tenue, strum, courbe de temps, vélocités.
- Générer : rythme, notes aléatoires, forme mélodique, accords, euclidien.
- L'aperçu est immédiat et la gamme du clip est respectée. Lis le chapitre `midi-tools` avant de commencer.

<!-- FILE: docs/spec/06-automation.md -->
# 6. Automation

## Afficher

- `A` bascule le mode Automation. Chaque piste montre alors une enveloppe par-dessus ses clips, choisie par deux menus : device, puis paramètre.
- Un bouton déplace l'enveloppe dans sa propre lane sous la piste. `Alt` (`Cmd`) en crée une par paramètre automatisé.
- Clic droit sur un paramètre : montrer son automation, dans la lane principale ou une nouvelle.
- Cliquer un paramètre en mode Automation affiche son enveloppe\*.

## Éditer

- Cliquer la ligne ajoute un point. Cliquer un point le supprime. Double-clic hors de la ligne ajoute un point à cet endroit.
- Tirer un segment le déplace. Avec une sélection de temps, des points sont créés à ses bords.
- `Alt/Option` en tirant un segment le courbe. `Alt/Option+double-clic` le redresse.
- `Shift` affine la valeur. `Alt` (`Cmd`) ignore la grille.
- Le menu contextuel permet de taper une valeur exacte. Avec plusieurs points, les autres suivent relativement.
- Un paramètre à états (bascule, choix) donne une enveloppe en paliers.
- Mode Dessin (`B`) : des paliers de la largeur de la grille. Grille coupée, le tracé est libre.
- Copier, coller, dupliquer et supprimer fonctionnent dans une lane et entre deux paramètres différents.

## Transformer une sélection

- Poignées haut et bas : étirer la valeur. Gauche et droite : étirer le temps. Coins : incliner. `Alt/Option` applique l'effet en miroir.
- Insérer une forme : sinus, triangle, dents de scie dans les deux sens, carré, rampes, ADSR. Les rampes s'adaptent aux valeurs voisines.
- « Simplify Envelope » réduit le nombre de points avec des segments droits ou courbes.

## Enregistrer

- Le bouton d'armement concerne toutes les pistes. En enregistrement dans l'arrangement, tout geste sur un paramètre s'écrit.
- À la souris, le paramètre revient à l'automation existante au relâchement. Avec un contrôleur MIDI, il garde la dernière valeur jusqu'à l'arrêt. Le manuel ne décrit cette règle que pour la Session View : confirme-la pour l'arrangement.
- Les mouvements faits dans la fenêtre d'un plugin s'enregistrent aussi.

## Suspendre et rétablir

- Changer un paramètre automatisé hors enregistrement suspend son automation : pastille grise, valeur tenue.
- Le bouton « Re-Enable Automation » s'allume dès qu'un paramètre est suspendu et les rétablit tous. Le menu contextuel en rétablit un seul.

## Clips et automation

L'automation suit les clips déplacés. Le verrou d'enveloppes la fixe au temps.

## Enveloppes de clip

- Un clip porte des enveloppes de modulation. Elles s'appliquent par-dessus la valeur automatisée, sans la remplacer.
- Audio : volume, transposition, pan, sends, paramètres de devices. MIDI : contrôleurs, pitch bend, pression.
- Une enveloppe peut avoir sa propre longueur de boucle, indépendante du clip.
- Lis le chapitre `clip-envelopes` avant de commencer.

<!-- FILE: docs/spec/07-mixer-routing.md -->
# 7. Mixer et routing

## Tranche

- Fader jusqu'à +6 dB\*, vumètre crête et RMS superposés, crête chiffrée cliquable pour la remettre à zéro.
- Une piste peut dépasser 0 dB sans saturer. Seules la sortie physique, Main et l'export écrêtent, et leur vumètre passe au rouge.
- Pan stéréo, ou pan séparé gauche et droite par le menu contextuel. Double-clic : retour au centre.
- Activateur (coupe la sortie), solo, arm.
- Retard de piste en millisecondes ou en échantillons, positif ou négatif.
- Indicateur de charge CPU à six segments par piste.
- Chaque section se montre ou se cache : entrées et sorties, sends, returns, retard, CPU. Les mêmes contrôles existent dans les en-têtes de l'arrangement et partagent leurs valeurs.

## Solo et arm

- Un seul solo à la fois, sauf avec `Ctrl/Cmd` ou si l'option « Exclusive » est coupée. Même règle pour l'arm.
- Le solo laisse audibles les pistes qui alimentent la piste écoutée, et celles qu'elle alimente. L'option « Solo in Place » garde aussi les returns.
- Avec l'arm exclusif, déposer un instrument sur une piste MIDI vide l'arme.

## Sends et returns

- Douze returns au maximum, nommés A, B, C.
- Un bouton Pre/Post par return, valable pour toutes les pistes. Post par défaut : le send est pris après le mixer. Pre : il ne dépend ni du volume, ni du pan, ni de l'activateur.
- Les sends d'un return vers un return sont désactivés par défaut, pour éviter les boucles.

## Groupes

Les pistes d'un groupe sortent dans le groupe, qui a sa chaîne et sa tranche. Un groupe peut en contenir d'autres.

## Entrées

- Deux menus par piste, type puis canal : entrée externe, autre piste, Main (« Resampling »), aucune. Pour le MIDI : tous les ports, un port, une piste, puis tous les canaux ou un seul.
- Depuis une piste, on choisit le point de prise : Pre FX, Post FX ou Post Mixer. Les chaînes d'un rack sont proposées aussi.
- Une piste MIDI peut écouter le MIDI d'une autre, pris après ses effets MIDI.

## Sorties

- Main, une autre piste, une sortie externe, ou « Sends Only ».
- Vers une piste, on choisit son entrée d'enregistrement ou directement un instrument ou un side-chain.
- Les sorties principales d'un plugin restent sur sa piste. Ses sorties supplémentaires ne s'entendent que si une piste audio les prend comme entrée.

## Monitoring

| Mode | Effet |
|---|---|
| Auto (défaut MIDI) | On entend l'entrée si la piste est armée, sauf pendant qu'un de ses clips joue |
| In | On entend toujours l'entrée, les clips de la piste se taisent, l'activateur devient bleu |
| Off (défaut audio) | On n'entend jamais l'entrée |

## Mono et stéréo

Les chaînes sont toujours stéréo. Une entrée mono est dupliquée et enregistrée en mono. Une sortie mono reçoit la somme atténuée de 6 dB.

## Clavier MIDI d'ordinateur

`M` l'active. La rangée du milieu joue les touches blanches à partir de C3, celle du dessus les noires. Les touches `Z` et `X` en position QWERTY (`W` et `X` sur un clavier AZERTY) changent d'octave, `C` et `V` la vélocité par pas de 20. `Shift` rend aux lettres leur rôle de raccourci.

<!-- FILE: docs/spec/08-devices.md -->
# 8. Devices et racks

## 1. Vue Device

- La chaîne de la piste sélectionnée se lit de gauche à droite : effets MIDI, instrument, effets audio. Un dépôt interdit est refusé, un effet audio posé sur une piste MIDI va après l'instrument.
- Un petit vumètre sépare les devices, notes ou audio selon l'endroit.
- Barre de titre : activateur, nom, hot-swap, enregistrement de preset. Double-clic : replier.
- Déplacer par la barre de titre, copier avec `Ctrl` ou `Option`, y compris vers une autre piste.
- Supprimer, couper, coller, dupliquer comme dans le reste de l'application. Un device désactivé ne consomme pas de CPU.
- `Q`\* ouvre le hot-swap : le navigateur propose des remplaçants, chargés un à un sur place.
- Comparaison A/B : deux états par device, avec copie de l'un vers l'autre.
- Presets propres à Trame, plus un preset par défaut par device.

## 2. Latence

La compensation est active par défaut et se désactive dans les options. Une option réduit la latence des pistes en monitoring.

## 3. Racks

- Quatre types : effets MIDI, effets audio, instruments, percussions. `Ctrl/Cmd+G` regroupe les devices sélectionnés, `Ctrl/Cmd+Shift+G` défait un rack à une seule chaîne.
- Les chaînes sont parallèles : même entrée, traitement en série dans chaque chaîne, sorties additionnées.
- Chaque chaîne a activateur, solo, nom et couleur, plus volume et pan sauf dans un rack MIDI. Les racks s'imbriquent.
- **Zones**, avec fondu à chaque bord : touches (0 à 127), vélocité (1 à 127), sélecteur de chaîne (0 à 127). Un rack d'effets audio n'a que le sélecteur, un Drum Rack n'a pas de zones.
- Le fondu atténue la vélocité dans un rack MIDI, le volume dans les autres.
- « Auto Select » surligne les chaînes qui reçoivent un signal.
- Une chaîne se glisse hors du rack vers une autre piste.

### Macros

- Seize au maximum, huit affichées par défaut.
- Mode Map : cliquer un paramètre, puis le bouton Map d'une macro. Un tableau règle minimum et maximum. Minimum au-dessus du maximum inverse le sens.
- Un paramètre mappé n'est plus réglable directement.
- Tirage aléatoire des macros, avec exclusion possible (le volume l'est par défaut). Variations : enregistrer, rappeler, écraser, renommer.

### Drum Rack

- 128 pads, un par note, affichés par seize. Déposer un son sur un pad vide crée une chaîne avec un sampler. Plusieurs sons remplissent les pads suivants.
- Glisser un pad sur un autre les échange. Avec `Alt` (`Cmd`), les deux se superposent.
- Par chaîne : note reçue, note jouée, choke group (16), sends.
- Six chaînes de retour au maximum, propres au rack.
- `D` bascule entre le rack et le dernier pad.

## 4. Devices natifs

Lis la page de référence du device équivalent avant de coder chacun. Reproduis ses paramètres et ses plages, pas son apparence.

| Device | Équivalent Live | Priorité | Points essentiels |
|---|---|---|---|
| Utilitaire | Utility | 1 | Gain, balance, largeur, mono, mono des basses, polarité, choix de canal |
| EQ 8 bandes | EQ Eight | 1 | Huit bandes, huit types, stéréo, L/R ou M/S, écoute d'une bande, spectre |
| Compresseur | Compressor | 1 | Crête ou RMS, genou, anticipation, side-chain avec EQ, courbe et réduction affichées |
| Filtre | Auto Filter | 1 | Types et pentes, drive, LFO synchronisé, suiveur d'enveloppe, side-chain |
| Delay | Delay | 1 | Temps synchronisés ou en ms par côté, filtre, modulation, ping-pong, freeze |
| Réverbération | Reverb | 1 | Pré-délai, premières réflexions, taille, decay, amortissement, freeze |
| Saturation | Saturator | 1 | Plusieurs courbes, couleur, soft clip, suréchantillonnage |
| Limiteur | Limiter | 1 | Plafond, relâchement automatique, anticipation, crête vraie |
| Sampler simple | Simpler | 1 | Modes classique, one-shot et tranches, warp, filtre, enveloppes, LFO |
| Synthé soustractif | dans l'esprit de Drift | 1 | Deux oscillateurs et bruit, filtre, deux enveloppes, LFO, matrice de modulation |
| Arpégiateur, accord, gamme, hauteur, durée, vélocité, aléatoire | effets MIDI de Live | 1 | Tous les paramètres d'origine |
| Gate, Auto Pan, Chorus, Phaser, Redux, spectre, accordeur | idem | 2 | |

« Slice to New MIDI Track » découpe un clip audio par transitoires, marqueurs ou division, crée un Drum Rack avec un sampler par tranche et un clip MIDI qui les rejoue.

<!-- FILE: docs/spec/09-plugins.md -->
# 9. Plugins

## Sources et scan

- VST3 : dossiers système, plus un dossier au choix. VST2 : dossier au choix, plus les dossiers système sous macOS et Linux. Les deux formats ne partagent pas un dossier.
- Linux : `~/.vst3`, `/usr/lib/vst3`, `/usr/local/lib/vst3`, et pour VST2 `~/.vst`, `/usr/lib/vst`, `/usr/local/lib/vst`.
- Scan au lancement, en arrière-plan, des fichiers nouveaux ou modifiés. Bouton « Rescan ». `Alt/Option+clic` efface la base et reprend tout.
- Maintenir `Alt/Option` au démarrage saute le scan.
- Un plugin fautif est listé avec la raison (plantage, délai dépassé, erreur) et un bouton pour réessayer.
- Le navigateur les classe par format, éditeur et catégorie, instruments et effets séparés.

## Dans la Vue Device

- Barre de titre : ouvrir la fenêtre, déplier les paramètres, Configure, presets.
- Pad X-Y avec un paramètre au choix par axe.
- Jusqu'à 64 paramètres : tous affichés en curseurs. Au-delà, le panneau est vide et se remplit avec Configure.
- **Configure** : ouvre la fenêtre du plugin, chaque paramètre touché s'ajoute au panneau. Glisser pour ordonner, `Suppr` pour retirer. Retirer un paramètre automatisé ou mappé demande confirmation.
- Un paramètre s'ajoute aussi quand on l'automatise ou qu'on le mappe. La liste est propre à l'instance.

## Fenêtres

- L'interface du plugin s'ouvre dans une fenêtre flottante, au-dessus de l'application, avec son échelle correcte sur écran HiDPI.
- Trois réglages : plusieurs fenêtres à la fois, masquer celles des pistes non sélectionnées, ouvrir automatiquement à l'ajout. `Ctrl/Cmd` à l'ouverture garde les autres ouvertes.
- `Ctrl+Alt+P` (`Cmd+Option+P`) montre ou cache toutes les fenêtres.
- Le plugin peut demander à changer de taille. La position est mémorisée.

## Paramètres et état

- Les valeurs circulent dans les deux sens entre fenêtre, panneau et automation.
- Un geste dans la fenêtre du plugin crée une seule étape d'historique.
- Presets VST3 en `.vstpreset`. Presets et banques VST2 en `.fxp` et `.fxb`.
- L'état complet est enregistré dans le projet. Un plugin absent laisse un device de remplacement qui garde état, paramètres et automation, et redevient actif quand le plugin revient.

## Audio et MIDI

- Le plugin reçoit tempo, signature, position, boucle et état de lecture.
- Side-chain : source, point de prise, gain, mélange, et mute de la source pour vérifier.
- Sorties multiples : chaque sortie supplémentaire se choisit comme entrée d'une piste audio.
- Plugin multitimbral : une piste MIDI par canal, envoyée vers la piste de l'instrument.
- MPE et expressions par note pour les plugins VST3 qui les acceptent.
- En export, le plugin passe en mode hors ligne.

<!-- FILE: docs/spec/10-enregistrement.md -->
# 10. Enregistrement et comping

## 1. Déclencher

- Le bouton d'enregistrement écrit sur toutes les pistes armées, en créant de nouveaux clips.
- L'option « Start Playback with Record » lance aussi la lecture. `Shift` inverse ce choix.
- `F9` enregistre, `Shift+F9` arme l'enregistrement sans démarrer.
- Le décompte, le punch et la boucle s'appliquent (voir `02-transport.md`).

## 2. Audio

- Fichiers WAV dans `Samples/Recorded`. Format et résolution réglables, 24 bits par défaut\*.
- La position tient compte de la latence d'entrée, de sortie et de la compensation manuelle.
- « Keep Monitoring Latency » est actif par défaut en monitoring In et Auto : l'enregistrement garde le décalage entendu par le musicien. À couper pour un instrument acoustique ou un monitoring externe.
- L'en-tête WAV est mis à jour régulièrement, pour qu'un fichier interrompu reste lisible.

## 3. MIDI

- « MIDI Arrangement Overdub » mélange les notes jouées à celles du clip.
- Quantification à l'enregistrement, réglée dans le menu Edit. C'est une étape d'historique séparée : on peut l'annuler sans perdre la prise.
- Enregistrement pas à pas : piste armée et pré-écoute active, `→` avance d'un pas de grille et pose les notes tenues, `←` avec les notes tenues les efface.
- **Capture MIDI** : récupère ce qui vient d'être joué sur une piste armée ou écoutée. À l'arrêt, dans un projet sans clip et sans automation de tempo, il déduit le tempo entre 80 et 160 BPM et cale la boucle. Sinon, il garde le tempo existant.

## 4. En boucle

Chaque passe est conservée. Le clip montre la dernière, et chaque passe va dans sa propre take lane.

## 5. Comping

Confirme cette section dans le chapitre `comping`, écrite de mémoire :

- `Ctrl+Alt+U` (`Cmd+Option+U`) montre les take lanes de la piste. `Shift+Alt+T` (`Shift+Option+T`) en ajoute une. On peut aussi y déposer des clips.
- `T` écoute une take lane à la place de la piste. Une seule à la fois.
- Sélectionner une plage dans une prise puis `Entrée`, ou la peindre en mode Dessin, la copie dans la lane principale.
- `Ctrl/Cmd+↑` `↓` remplace la sélection de la lane principale par la prise voisine.
- Un surlignage montre d'où vient chaque morceau. Des fondus courts sont posés aux jonctions.
- Les prises se renomment, se dupliquent, se réordonnent et se suppriment. Elles existent pour l'audio et le MIDI.

<!-- FILE: docs/spec/11-navigateur-projets-export.md -->
# 11. Navigateur, projets, export

## Navigateur

- Trois zones : collections de couleur et catégories (sons, percussions, instruments, effets audio, effets MIDI, plugins, clips, samples), lieux (bibliothèque, projet courant, dossiers ajoutés), résultats.
- `Ctrl/Cmd+F` va à la recherche en sélectionnant le texte présent. Filtres par étiquettes, combinables. Boutons précédent et suivant.
- Pré-écoute au clic, calée sur le tempo du projet, ou brute au choix. Volume propre.
- Glisser vers une piste, un espace vide, un pad ou un device. `Entrée` ou double-clic charge sur la piste sélectionnée.
- L'index est dans SQLite, tenu à jour par surveillance des dossiers. Rien ne bloque l'interface.

## Projets

```
Mon Morceau Project/
├── Mon Morceau.trame
├── Backup/
└── Samples/
    ├── Imported/
    ├── Recorded/
    └── Processed/   Consolidate, Crop, Freeze, Reverse, Bounce
```

- Avant la première sauvegarde, les fichiers vont dans un dossier temporaire.
- Un sample importé est référencé, pas copié. « Collect All and Save » copie tout dans le projet.
- Fichier manquant : signalé dans la barre d'état, clip muet, recherche automatique puis choix à la main.
- Modèles de projet et projet par défaut. Un clip ou une piste se glisse d'un projet vers un autre par le navigateur.

## Freeze et bounce

- **Freeze** : rend la piste avec ses devices et libère le CPU. On peut encore régler le mixer et déplacer, copier ou couper les clips, mais plus toucher aux devices. Réversible. **Flatten** remplace la piste par l'audio.
- **Bounce to New Track** (`Ctrl/Cmd+B`) rend la sélection sur une nouvelle piste audio. **Bounce in Place** remplace la piste.
- **Paste Bounced Audio** (`Ctrl+Alt+V`, `Cmd+Option+V`) colle le rendu de ce qui a été copié.
- Lis les chapitres `bounce-to-audio` et `computer-audio-resources-and-strategies`.

## Export

- `Ctrl/Cmd+Shift+R`\*. Source : Main, une piste, les pistes sélectionnées, ou chacune dans son fichier avec ou sans returns et effets de Main.
- Plage : la sélection, la boucle ou le morceau. « Render as Loop » fait deux tours et garde le second, pour que les queues de réverbération bouclent.
- WAV, AIFF ou FLAC en 16, 24 et 32 bits. Conversion de fréquence, normalisation, mono, dither. Pas de MP3 en première version.
- Hors ligne et plus vite que le temps réel, avec progression, annulation et mesure LUFS à la fin.
- Export d'un clip MIDI en `.mid`.

<!-- FILE: docs/spec/12-raccourcis.md -->
# 12. Raccourcis

Tout passe par une table `keymap` modifiable, avec un contexte par ligne. Sans précision, macOS remplace `Ctrl` par `Cmd` et `Alt` par `Option`. Sur un Mac, `Suppr` désigne la touche Delete.

## Général

| Action | Windows, Linux | macOS |
|---|---|---|
| Annuler | `Ctrl+Z` | `Cmd+Z` |
| Rétablir | `Ctrl+Y` | `Cmd+Shift+Z` |
| Copier, couper, coller, tout sélectionner | `Ctrl+C`, `X`, `V`, `A` | `Cmd+C`, `X`, `V`, `A` |
| Dupliquer | `Ctrl+D` | `Cmd+D` |
| Renommer | `Ctrl+R` | `Cmd+R` |
| Activer ou désactiver | `0` | `0` |
| Valeur par défaut | `Suppr` | `Suppr` |
| Enregistrer, enregistrer sous\* | `Ctrl+S`, `Ctrl+Shift+S` | `Cmd+S`, `Cmd+Shift+S` |
| Exporter\* | `Ctrl+Shift+R` | `Cmd+Shift+R` |
| Réglages | `Ctrl+,` | `Cmd+,` |
| Plein écran | `F11` | `Ctrl+Cmd+F` |
| Palette de commandes (Trame) | `Ctrl+Shift+P` | `Cmd+Shift+P` |

## Affichage

| Action | Windows, Linux | macOS |
|---|---|---|
| Navigateur | `Ctrl+Alt+B` | `Cmd+Option+B` |
| Mixer | `Ctrl+Alt+M` | `Cmd+Option+M` |
| Entrées et sorties, sends, returns | `Ctrl+Alt+I`, `S`, `R` | `Cmd+Option+I`, `S`, `R` |
| Vue Clip, Vue Device\* | `Ctrl+Alt+3`, `4` | `Cmd+Option+3`, `4` |
| Alterner Vue Clip et Vue Device | `Shift+Tab` | `Shift+Tab` |
| Vue Clip au maximum | `Ctrl+Alt+E` | `Cmd+Option+E` |
| Fenêtres de plugins | `Ctrl+Alt+P` | `Cmd+Option+P` |
| Zoomer, dézoomer l'interface | `Ctrl++`, `Ctrl+-` | `Cmd++`, `Cmd+-` |
| Rechercher dans le navigateur | `Ctrl+F` | `Cmd+F` |

## Transport

| Action | Windows, Linux | macOS |
|---|---|---|
| Lecture depuis le marqueur, stop | `Espace` | `Espace` |
| Reprendre où la lecture s'est arrêtée | `Shift+Espace` | `Shift+Espace` |
| Retour au début | `Home` | `Fn+←` |
| Enregistrer | `F9` | `F9` |
| Armer l'enregistrement | `Shift+F9` | `Shift+F9` |
| Métronome | `O` | `O` |
| Suivi de la lecture | `Alt+Shift+F` | `Option+Shift+F` |
| Boucler la sélection | `Ctrl+L` | `Cmd+L` |
| Quantification globale | `Ctrl+6` à `Ctrl+0` | `Cmd+6` à `Cmd+0` |
| Capture MIDI\* | `Ctrl+Shift+C` | `Cmd+Shift+C` |

## Arrangement

| Action | Windows, Linux | macOS |
|---|---|---|
| Couper le clip | `Ctrl+E` | `Cmd+E` |
| Consolider | `Ctrl+J` | `Cmd+J` |
| Fondu, fondu enchaîné | `Ctrl+Alt+F` | `Cmd+Option+F` |
| Inverser l'audio | `R` | `R` |
| Couper, coller, dupliquer du temps | `Ctrl+Shift+X`, `V`, `D` | `Cmd+Shift+X`, `V`, `D` |
| Supprimer du temps\* | `Ctrl+Shift+Suppr` | `Cmd+Shift+Suppr` |
| Insérer du silence\* | `Ctrl+I` | `Cmd+I` |
| Zoom sur la sélection, retour | `Z`, `X` | `Z`, `X` |
| Ajuster hauteur, largeur | `H`, `W` | `H`, `W` |
| Déplier la piste, toutes les pistes | `U`, `Alt+U` | `U`, `Option+U` |
| Hauteur de piste | `Alt++`, `Alt+-` | `Option++`, `Option+-` |
| Grille : resserrer, élargir, triolets, aimantation, fixe | `Ctrl+1` à `Ctrl+5` | `Cmd+1` à `Cmd+5` |
| Mode Automation | `A` | `A` |
| Mode Dessin | `B` | `B` |
| Supprimer l'automation du paramètre | `Ctrl+Retour arrière` | `Cmd+Suppr` |

## Pistes

| Action | Windows, Linux | macOS |
|---|---|---|
| Nouvelle piste audio, MIDI | `Ctrl+T`, `Ctrl+Shift+T` | `Cmd+T`, `Cmd+Shift+T` |
| Nouveau return | `Ctrl+Alt+T` | `Cmd+Option+T` |
| Grouper, dégrouper | `Ctrl+G`, `Ctrl+Shift+G` | `Cmd+G`, `Cmd+Shift+G` |
| Armer, solo | `C`, `S` | `C`, `S` |
| Geler\* | `Ctrl+Alt+Shift+F` | `Cmd+Option+Shift+F` |
| Bounce sur nouvelle piste | `Ctrl+B` | `Cmd+B` |
| Coller le rendu | `Ctrl+Alt+V` | `Cmd+Option+V` |
| Take lanes, ajouter une lane | `Ctrl+Alt+U`, `Shift+Alt+T` | `Cmd+Option+U`, `Shift+Option+T` |
| Écouter une prise | `T` | `T` |

## Vue Clip

| Action | Windows, Linux | macOS |
|---|---|---|
| Insérer un clip MIDI | `Ctrl+Shift+M` | `Cmd+Shift+M` |
| Quantifier, réglages | `Ctrl+U`, `Ctrl+Shift+U` | `Cmd+U`, `Cmd+Shift+U` |
| Replier sur les notes, sur la gamme, surligner la gamme | `F`, `G`, `K` | `F`, `G`, `K` |
| Focus | `N` | `N` |
| Couper ou hacher, joindre | `Ctrl+E`, `Ctrl+J` | `Cmd+E`, `Cmd+J` |
| Étendre les notes à la plage | `Ctrl+Alt+J` | `Cmd+Option+J` |
| Rogner | `Ctrl+Shift+J` | `Cmd+Shift+J` |
| Inverser la sélection | `Ctrl+Shift+A` | `Cmd+Shift+A` |
| Groupe de probabilité, dégrouper | `Ctrl+G`, `Ctrl+Shift+G` | `Cmd+G`, `Cmd+Shift+G` |
| Marqueur de warp, transitoire | `Ctrl+I`, `Ctrl+Shift+I` | `Cmd+I`, `Cmd+Shift+I` |

## Devices et mappage

| Action | Windows, Linux | macOS |
|---|---|---|
| Regrouper en rack, dégrouper | `Ctrl+G`, `Ctrl+Shift+G` | `Cmd+G`, `Cmd+Shift+G` |
| Hot-swap\* | `Q` | `Q` |
| Drum Rack ou dernier pad | `D` | `D` |
| Clavier MIDI d'ordinateur | `M` | `M` |
| Mappage MIDI, mappage clavier\* | `Ctrl+M`, `Ctrl+K` | `Cmd+M`, `Cmd+K` |

## Modificateurs à la souris

| Geste | Windows, Linux | macOS |
|---|---|---|
| Suspendre l'aimantation | `Alt` | `Cmd` |
| Copier en glissant | `Ctrl` | `Option` |
| Réglage fin | `Shift` | `Shift` |
| Faire glisser le contenu d'un clip | `Ctrl+Shift` | `Shift+Option` |
| Courber un segment d'automation | `Alt` | `Option` |
| Aller au bord de clip ou à la note voisine | `Ctrl+flèche` | `Option+flèche` |

`Tab` et `F10` servent à la Session View dans Live. Laisse-les libres.
