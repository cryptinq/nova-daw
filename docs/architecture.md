# Architecture

## Stack

Ce jeu de versions se résout et compile d'un bloc avec Rust 1.97 sous Ubuntu 24.04 (vérifié le 22/12/2026). egui 0.38 demande au moins Rust 1.95.

| Besoin | Crates | À savoir |
|---|---|---|
| Interface | `eframe` 0.38, `egui_extras` 0.38, `egui-phosphor` 0.15 | Rendu `wgpu`. Utilise le `wgpu` réexporté par `eframe` (version 30), sans ajouter `wgpu` 31 |
| Captures d'interface | `egui_kittest` 0.38 (`wgpu`, `snapshot`) | Marche sans écran ni GPU avec le paquet `mesa-vulkan-drivers` |
| Audio | `cpal` 0.18 | WASAPI, CoreAudio, ALSA. Options `asio`, `jack`, `pipewire`, `realtime-dbus`. L'entrée et la sortie sont deux flux séparés, à relier par un anneau d'une période de réserve. Sous Linux, `jack` via PipeWire : `pipewire` exige libpipewire ≥ 0.3.53 (voir `decisions/0003`) |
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
- **ASIO** : GPLv3 ou licence propriétaire Steinberg. Nova étant sous GPL-3.0-or-later, l'option `asio` peut partir dans les binaires Windows (voir `decisions/0001`). Elle reste désactivée par défaut dans les compilations locales.
- **Nova** : GPL-3.0-or-later. Les crates du workspace sont privées et ignorées par `cargo deny`.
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
| `nova-core` | Document, temps musical, édition, historique. Ni thread ni entrée-sortie, `forbid(unsafe_code)` |
| `nova-dsp` | Warp, devices natifs, mesures |
| `nova-engine` | Plan de rendu, transport, ordonnancement, compensation, rendu hors ligne |
| `nova-plugins` | Trait commun, VST3, VST2, catalogue |
| `nova-probe` | Binaire de scan, lancé une fois par plugin |
| `nova-io` | Périphériques audio et MIDI, décodage, lecture disque, analyse, crêtes |
| `nova-project` | Format de projet, migrations, dossiers, sauvegardes |
| `nova-ui` | Thème, widgets, vues |
| `nova-app` | Application |
| `nova-cli` | Rendu et bancs d'essai sans interface |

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
- Le scan sûr lance un binaire `vst3-host-probe` placé à côté de l'exécutable. Il n'est pas compilé quand la crate est une dépendance : déclare un binaire de ce nom dans `nova-probe`, qui appelle `get_detailed_plugin_info` et écrit le JSON sur la sortie standard. Même principe pour `vst3-host-helper` si tu actives l'isolation.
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

- `.nova` : JSON compressé en zstd, avec `schema_version` et des migrations testées. États de plugins en base64.
- Écriture atomique : fichier temporaire puis renommage. Les dix versions précédentes vont dans `Backup/`.
- Un fichier de récupération est écrit en arrière-plan après chaque série d'éditions. Après un plantage, l'application propose de le rouvrir.

## Budgets

| Mesure | Cible |
|---|---|
| CPU par image, 50 pistes × 60 clips visibles, 2560 × 1440, release, 95e centile | 6 ms |
| CPU à l'arrêt, fenêtre visible | aucun redessin sans événement |
| Démarrage hors scan | 2 s |
| 32 pistes, 64 devices natifs, buffer 128 à 48 kHz, 4 cœurs | 50 % de charge audio |

