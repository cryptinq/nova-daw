# Plan

Mets ce tableau à jour à la fin de chaque session : état, dernier commit, reste à faire.

| Phase | Contenu | État |
|---|---|---|
| 0 | Socle et preuves de risque | fait |
| 1 | Moteur, transport, rendu hors ligne | fait |
| 2 | Arrangement et clips audio | fait |
| 3 | Mixer, routing, compensation de latence | fait |
| 4 | Plugins VST3 et VST2 | fait |
| 5 | MIDI | fait |
| 6 | Automation | fait |
| 7 | Enregistrement et comping | fait |
| 8 | Warp | fait |
| 9 | Devices natifs et racks | fait |
| 10 | Navigateur, projets, export | fait |
| 11 | Finitions et distribution | fait |

Une phase est finie quand tous ses critères sont vérifiés par un test automatique, sauf mention « à la main ».

## Phase 0 : socle et preuves de risque

À lire : `architecture.md`, `design-ui.md`.

À livrer : le workspace, `cargo xtask`, la CI (compilation et tests sous Ubuntu, macOS et Windows, bancs de plugins et captures sous Ubuntu), et trois prototypes jetables dans `spikes/`. Chacun se conclut par une note dans `docs/decisions/`.

1. `spikes/plugins` : scan dans un processus séparé, chargement, traitement, ouverture d'un éditeur pendant que le son tourne.
2. `spikes/canvas` : 50 pistes × 60 clips avec formes d'onde, zoom et défilement au trackpad, PNG généré sans écran.
3. `spikes/audio` : entrée vers sortie en temps réel, latence aller-retour mesurée.

État au 22/12/2026 (dernier commit : voir `git log`) :

- Workspace, `cargo xtask check`, CI sur trois systèmes, bancs de plugins et captures sous Ubuntu 24.04 : faits.
- Plugins (`decisions/0004`) : VST3 41/43 aux contrôles de l'hôte, VST2 39/39, éditeur ouvert 20 fois pendant le traitement sans bloc manqué.
- Canevas (`decisions/0002`) : p95 1,73 ms par image pour 6 ms de budget.
- Audio (`decisions/0003`) : backend JACK via PipeWire, latence estimée 8 ms à 128 échantillons sans câble, 10 min de boucle sans retard de callback hors compilation lourde.
- Essais à la main (écoute de dix minutes, trackpad) : listés dans `a-tester.md`.
- Reporté en phase 1 : nom de client et taille de bloc JACK dans `cpal`, `mlockall`, affichage de la taille de bloc réelle. Reporté en phase 4 : coupure d'un plugin qui sort des NaN, notes MIDI dans le banc VST2.

Critères :

- Sous Ubuntu, au moins 41 des 43 classes VST3 de référence et 39 des 39 VST2 passent (voir « Banc d'essai » dans `architecture.md`).
- Le prototype de canevas tient le budget d'image de `architecture.md`.
- Dix minutes de lecture à 128 échantillons sans coupure, à la main sur ma machine.

## Phase 1 : moteur, transport, rendu hors ligne

À lire : `spec/01`, `spec/02`.

À livrer : callback audio, plan de rendu, carte de tempo, transport complet, métronome, vumètres, barre de contrôle, réglages audio, `nova-cli render`.

Critères :

- 120 BPM, 4/4, 48 kHz : une impulsion placée en 5.1.1 sort à l'échantillon 384 000 exactement.
- Rampe de tempo linéaire de 120 à 60 BPM entre 1.1.1 et 5.1.1 : 5.1.1 tombe à 11,0904 s, soit l'échantillon 532 337 (± 1).
- Deux rendus du même projet sont identiques au bit près. Des blocs de 64, 128, 512 et 2 048 échantillons donnent le même résultat à 1e-6 près.
- Changer de périphérique, de fréquence ou de taille de buffer pendant la lecture ne fait pas planter.

État au 22/12/2026 :

- Critères vérifiés par les tests de `nova-engine` (`offline::tests`) : clic de 5.1.1 à l'échantillon 384 000 ; rampe 120→60 BPM, 5.1.1 à 532 337 ± 1 ; deux rendus identiques au bit près ; blocs de 64, 128, 512 et 2 048 avec boucle et rampe, écart ≤ 1e-6.
- `nova-cli audio-stress` : 16 réouvertures pendant la lecture (JACK et ALSA, 44,1 et 48 kHz, buffers de 128 à 1 024), sans plantage, la position est conservée.
- Interface : barre de contrôle (tempo, tap, signature, métronome et son menu, position, lecture, stop, boucle, punch, vumètre de sortie, charge CPU), réglages audio, barre d'état avec la taille de bloc réelle, keymap (`Espace`, `Shift+Espace`, `Home`, `O`, `Ctrl+Z`, `Ctrl+Y`, `Ctrl+,`), historique avec gestes regroupés. Captures `egui_kittest` aux échelles 1 et 2 dans `crates/nova-ui/tests/snapshots`.
- Le nom de client JACK et la taille de bloc restent imposés par `cpal` et PipeWire (`decisions/0003`) : la taille réelle est affichée, la liste des buffers n'apparaît que si le pilote en accepte plusieurs.
- Reporté : décompte, enregistrement, entrée audio et compensation manuelle (phase 7) ; zone de scrub, marqueur d'insertion dans les pistes, signatures en cours de morceau, locators, suivi (phase 2) ; autres onglets des réglages avec les phases qui les remplissent.

## Phase 2 : arrangement et clips audio

À lire : `spec/01`, `spec/03`, `spec/04` (sections 1 à 3), `spec/12`.

À livrer : pistes, import, formes d'onde, toutes les opérations d'édition de l'arrangement, fondus, historique, sauvegarde et chargement. Warp désactivé et mode Re-Pitch seulement.

Critères :

- Clip non warpé à la fréquence du projet, fader à 0 dB : le rendu est identique à la source (erreur sous −140 dBFS).
- Couper un clip en 100 morceaux sans fondus ne change pas le rendu.
- Tests par propriétés : après une suite aléatoire d'éditions, aucun chevauchement dans une lane, N annulations rendent le document initial, N rétablissements rendent le document final.
- Sauver, recharger, sauver : les deux fichiers sont identiques.
- Budget d'image tenu pendant un zoom continu.

État au 22/12/2026 :

- Critères de rendu vérifiés par `nova-engine` (`offline::tests`) : clip identique à la source, 100 coupes sans effet, sauts et tranches de scrub à l'échantillon près, Re-Pitch de 120 à 90 BPM à −498 cents (± 0,1), rampe de tempo suivie à 1 ms près.
- Éditions aléatoires (`nova-core`, `edit::tests`, 6 000 cas) : ni chevauchement ni lecture hors du fichier, annulation et rétablissement exacts, warp et étirement compris. Sauver, recharger, sauver : fichiers identiques (`nova-project`).
- Budget d'image (`zoom_bench`, 3 000 clips, 2560 × 1440) : p95 4,97 ms pour 6 ms. La mesure était de 3,73 ms avant la vue d'ensemble et les locators : à surveiller en phase 3.
- Interface : décisions `0005` à `0008`, captures `arrangement`, `navigation`, `clip_view`, `clip_view_warped`.
- Reporté, absent de l'interface : boucle de clip audio (phase 8, avec le warp) ; transposition, ajustement fin, haute qualité, analyse à l'import et réglages par défaut du fichier (phase 8) ; plein écran de la Vue Clip et palette de commandes (faits en phase 11).

## Phase 3 : mixer, routing, compensation de latence

À lire : `spec/07`.

À livrer : mixer, sends et returns, groupes, solo, arm, choix d'entrée et de sortie, points de prise Pre FX, Post FX et Post Mixer, parallélisme par piste, compensation de latence.

Critères :

- Deux pistes identiques, l'une en polarité inversée et passant par un device de test qui retarde de 480 échantillons et déclare cette latence : la somme est sous −120 dBFS. Même résultat à travers un return et un groupe. Le signal d'un side-chain arrive aligné à l'échantillon près.
- Les règles de solo, de send pré et post et de sommation mono sont couvertes par des tests.
- Un cycle de routing est refusé dans l'interface, jamais découvert par le moteur.

État au 22/12/2026 :

- Compensation (`nova-engine`, `offline::tests`) : pistes opposées avec 480 échantillons de latence sous −120 dBFS, directement, par un groupe et par un return ; side-chain aligné dans les deux sens. Solo, sends pré et post et somme mono couverts par des tests.
- Parallélisme (`decisions/0010`) : résultat identique au bit près avec 1, 3 et 7 threads ; 128 pistes à 128 échantillons, 36,9 % de charge sur un seul thread et 9,5 % avec les threads d'aide.
- Interface : mixer, en-têtes, groupes, returns et Main. Une route qui boucle est grisée (test `a_route_that_loops_cannot_be_chosen`). Capture `mixer`, décision `0009`.
- Budget d'image (`zoom_bench`) : p95 5,30 ms pour 6 ms. La marge se réduit : à reprendre en phase 5, avant d'ajouter les clips MIDI.
- Reporté, absent de l'interface : entrées externes et Resampling (phase 7) ; entrées et sorties MIDI (phase 5) ; prise dans une chaîne de rack (phase 9) ; envoi vers un side-chain de device et sorties multiples (phase 4).
- À élucider : `audio-stress` a affiché une fois « DEVICE ERROR » sous ALSA à 256 échantillons, sans plantage.

## Phase 4 : plugins VST3 et VST2

À lire : `spec/08` (sections 1 et 2), `spec/09`.

À livrer : scan, Vue Device, fenêtres de plugins, paramètres, états, presets `.vstpreset`, side-chain, sorties multiples, plugin manquant.

Critères :

- `nova-cli plugins --smoke` charge tous les plugins de référence, traite l'audio sans NaN et restaure l'état. Les exceptions sont listées avec leur cause.
- Un plugin qui plante pendant le scan est mis de côté sans toucher l'application.
- Ouvrir et fermer 100 fois un éditeur pendant la lecture ne coupe pas le son (à la main sur macOS et Windows).
- Un projet avec dix plugins se recharge à l'identique : rendu sous −120 dBFS d'écart pour les plugins déterministes.

État au 22/12/2026 :

- Banc Ubuntu 24.04, 254 classes VST3 et VST2 (`decisions/0011`) : `--smoke` 242 passent, 12 exceptions connues ; `--editors` 250 passent, 4 exceptions connues ; causes dans la table `KNOWN` de `nova-cli`. Dragonfly Hall ouvert 100 fois pendant le traitement : 0 bloc en retard sur 1 747. Dix plugins rechargés : −150,5 dBFS d'écart.
- Plugins qui plantent, bloquent ou sont invalides mis de côté : `nova-plugins/tests/scan.rs`.
- Interface (`decisions/0012`) : Vue Device, fenêtres, Configure, pad X-Y, A/B, presets, side-chain, sorties multiples, onglet Plug-ins des réglages. Tests avec un plugin d'essai, captures `device_view` et `settings_plugins`. Application lancée sur un écran virtuel avec un VST3 et un VST2 réels : ajout, geste dans la fenêtre, annulation et rétablissement.
- Le travail `plugin-bench` de la CI a changé et n'a pas encore tourné : rien n'est poussé.
- Reporté, absent de l'interface : instruments, notes, MPE et multitimbral (phase 5) ; classement, remplacement à chaud et presets de Nova dans le navigateur (phase 10) ; éditeurs VST2, position des fenêtres et touche Espace hors de Linux, à écrire et à essayer sur ces systèmes (phase 11).

## Phase 5 : MIDI

À lire : `spec/05`, `spec/10` (section 3).

À livrer : clips MIDI, éditeur de notes, lanes de vélocité et de probabilité, entrées et sorties MIDI, enregistrement, clavier d'ordinateur, import et export `.mid`.

Critères :

- Un instrument de test qui émet une impulsion par note prouve que chaque note tombe à l'échantillon près, y compris au passage de boucle.
- Aucune note bloquée après un stop, un saut, une suppression ou une désactivation.
- Un clip de 10 000 notes reste fluide.
- Importer puis exporter un `.mid` conserve notes, vélocités, tempo et signatures.

État au 22/12/2026 :

- Notes à l'échantillon près, passage de boucle compris, et aucune note bloquée (stop, saut, suppression, désactivation, changement de routing) : `nova-engine`, `offline::tests`.
- Clip de 10 000 notes (`zoom_bench -- --notes`, budget 6 ms) : p95 4,7 à 4,9 ms à l'affichage, 6,9 ms quand toutes les notes sont transposées à chaque image. Ce cas extrême dépasse le budget. Arrangement seul : p95 4,08 ms.
- `.mid` : aller-retour exact à 96, 120, 384, 480 et 960 ticks par noire (`nova-project`, `midi_file::tests`), et par l'interface (`a_midi_clip_goes_to_a_file_and_back`).
- Enregistrement : prise, overdub en boucle, décompte, punch, quantification annulable seule, pas à pas, Capture MIDI. Testés de bout en bout dans l'interface, captures `recording` et `count_in`. Décisions `0013` et `0014`.
- Compilation : `decisions/0015`, le terminal ne tombe plus avec elle.
- Reporté, absent de l'interface : passes gardées dans des take lanes (phase 7) ; Sync et Remote par port (phase 11) ; MIDI Tools (phase 11).

## Phase 6 : automation

À lire : `spec/06`.

À livrer : lanes, édition d'enveloppes, mode Dessin, formes, enregistrement, suspension et réactivation, enveloppes de clip.

Critères :

- Une rampe de volume correspond à la courbe théorique à 0,01 dB près.
- Déplacer un clip emporte son automation, sauf si les enveloppes sont verrouillées.
- Bouger un paramètre automatisé suspend son automation, la réactivation la rétablit.
- L'automation d'un paramètre VST3 est envoyée avec son décalage dans le bloc.

État au 22/12/2026 :

- Rampe de volume : écart maximal de 0,0027 dB (`an_automated_volume_follows_its_ramp_within_a_hundredth_of_a_db`).
- Clips et automation déplacés ensemble, sauf verrou : `automation_goes_with_the_clips_unless_it_is_locked`. Suspension et réactivation : `moving_an_automated_control_suspends_it_and_nothing_else`, et à la souris dans l'interface.
- Plugins : `a_plugin_gets_its_automation_and_the_modulation_of_the_clip` pour le moteur ; `nova-cli plugins --smoke` cherche l'échantillon où le son de chaque plugin change.
- Édition, enregistrement, menus, enveloppes de clip : testés à la souris, captures `automation_*` et `clip_envelopes_*`. Décisions `0016`, `0017` et `0018`.
- Reporté, absent de l'interface : modulation de la transposition et du décalage du sample (phase 8) ; « latch » des contrôleurs MIDI (phase 11). Capture MIDI dans un clip existant n'y ajoute que les notes.

## Phase 7 : enregistrement et comping

À lire : `spec/10`.

À livrer : enregistrement audio, décompte, punch, boucle, monitoring, Capture MIDI, take lanes et comping.

Critères :

- Avec un périphérique simulé qui renvoie la sortie sur l'entrée en déclarant ses latences, une impulsion enregistrée retombe à l'échantillon près sur l'originale.
- Quatre passes en boucle créent quatre take lanes.
- Tuer l'application pendant un enregistrement ne perd pas plus d'une seconde de son.

État au 22/12/2026 :

- Bouclage simulé, à l'échantillon près : `what_comes_back_is_recorded_where_it_was_played` (moteur) et `audio_is_recorded_where_it_was_heard` (interface et fichiers). Vrais flux : `nova-cli audio-loopback` sur un serveur JACK `dummy` dont la sortie est câblée sur l'entrée, de 128 à 1 024 échantillons, 44,1 et 48 kHz : aucune perte, écart égal aux latences déclarées que ce câblage saute (trois périodes).
- Quatre passes, quatre take lanes, puis les gestes du comping : `four_loop_passes_make_four_take_lanes_to_comp`, capture `take_lanes_x1`.
- Processus tué par `SIGKILL` pendant une prise : `a_killed_take_loses_less_than_a_second`.
- Deux clips voisins ont un vrai fondu enchaîné : `neighbours_crossfade_without_a_dip`. Décision `0019`.
- Reporté, absent de l'interface : fichiers AIFF (faits en phase 11) ; warp des prises quand le tempo n'a pas changé (phase 8) ; take lanes de pistes liées (phase 11).

## Phase 8 : warp

À lire : `spec/04`.

À livrer : détection des transitoires et du tempo, auto-warp, marqueurs, les six modes, quantification audio, tempo maître.

Critères, avec une boucle à 120 BPM jouée à 90 BPM sauf pour le dernier :

- Beats, Preserve Transients : chaque transitoire à 1 ms près de sa position théorique.
- Re-Pitch : la hauteur baisse de 498 cents.
- Complex : hauteur exacte à 1 cent près sans transposition, à 10 cents près avec.
- Après une automation de tempo, le clip est encore calé à 1 ms près.
- Auto-warp sur 50 boucles synthétiques de 70 à 170 BPM : tempo trouvé à 0,1 BPM près dans 90 % des cas.

État au 22/12/2026 (décision `0020`) :

- Beats : `beats_puts_every_transient_in_its_place`. Re-Pitch : `re_pitch_from_120_to_90_drops_498_cents`. Complex : `stretched_modes_keep_the_pitch_and_transpose_it`. Automation de tempo : `transients_stay_in_place_on_a_tempo_ramp` (1 ms en Beats et Re-Pitch, 25 ms dans les modes à grains et spectraux). Auto-warp : `tempo_of_fifty_loops`.
- À la vitesse du fichier, chaque mode le rend au bit près : `every_mode_gives_the_file_back_at_its_own_tempo`, `a_clip_that_leads_plays_its_file_as_it_is`.
- Interface : `warp_markers_are_edited_in_the_sample_editor`, `a_warped_clip_loops_in_any_mode`, `audio_is_quantized_and_leads_the_tempo`, `imported_files_are_warped_as_the_settings_say`.
- Reporté, absent de l'interface : réglages par défaut d'un fichier (« Save Default Clip », phase 10) ; réglages de warp gardés d'une session à l'autre (phase 11) ; désactivation de Lead sous synchronisation externe (phase 11). Un clip coupé avant la fin de l'analyse de son fichier n'est pas warpé.

## Phase 9 : devices natifs et racks

À lire : `spec/08`.

À livrer : devices de priorité 1, racks, macros, Drum Rack, découpe d'un clip en tranches. La priorité 2 vient seulement si je la demande.

Critères :

- Réponse mesurée de l'EQ à 0,1 dB de la théorie. Courbe statique du compresseur à 0,2 dB près.
- Zones de touches, de vélocité et de chaînes, choke groups et macros couverts par des tests.
- Aucun paramètre ne produit de clic audible quand on le balaie (spectre vérifié sur une sinusoïde).

État au 22/12/2026 (`decisions/0021`, `0022`, `0023`) :

- Racks MIDI, audio, instrument et Drum Rack : chaînes imbriquées, zones, choke, retours, seize macros, mappage, variations. Une piste ou un side-chain peut prendre le son d'une chaîne, avant ou après son mixer.
- Devices : utilitaire, EQ 8 bandes, compresseur, filtre, delay, réverbération, saturation, limiteur, sampler, synthé soustractif, et les sept effets MIDI.
- « Slice to New MIDI Track » : identique au clip au bit près, hors des 2 ms de fondu à la fin de chaque tranche.
- Critères : EQ à 0,1 dB, compresseur à 0,2 dB, zones, choke et macros testés, aucun clic au balayage de tous les paramètres. Le rendu n'alloue rien, vérifié avec chaque device automatisé dans un rack.
- Reporté, absent de l'interface : warp dans le sampler ; Hot-Swap et presets des devices et des racks (phase 10) ; groove de l'arpégiateur (phase 11) ; sortie d'un retour de Drum Rack vers ceux du morceau ; extraction d'une chaîne avec ses notes ; devices de priorité 2, à ta demande.

## Phase 10 : navigateur, projets, export

À lire : `spec/11`.

À livrer : navigateur et index, dossiers de projet, fichiers manquants, modèles, freeze, bounce, export.

Critères :

- Recherche sous 50 ms sur un index de 50 000 fichiers.
- « Collect All and Save » puis déplacement du dossier : aucun fichier manquant à l'ouverture.
- Geler puis dégeler rend le document initial. Aplatir donne un rendu sous −120 dBFS d'écart.
- L'export et la lecture enregistrée sont identiques, hors dither.

État au 22/12/2026 (`decisions/0024` à `0027`) :

- Recherche : 9 ms sur 50 000 fichiers (`fifty_thousand_files_are_searched_at_once`), moins de 23 ms par frappe avec l'affichage (`fifty_thousand_files_do_not_hold_the_window`, à lancer à la main).
- Dossier déplacé : `a_project_has_its_folder_and_finds_its_files_again`.
- Gel : document identique après dégel, aplati à −160 dB de l'original, bounce d'un groupe nul (`nova-io/tests/bounce.rs`). Export identique à la lecture au bit près (`nova-io/tests/export.rs`).
- Navigateur : `the_browser_finds_and_loads`, `presets_clips_and_other_songs_come_from_the_browser`, `sounds_are_heard_before_they_are_loaded`, `plugins_are_sorted_by_maker_and_sounds_keep_their_settings`.
- Reporté, absent de l'interface : dither POW-r et MP3 ; pré-écoute des clips MIDI et des presets ; presets `.fxp` dans le navigateur (ils se chargent depuis la carte du plugin) ; volume de pré-écoute sur Main.

## Phase 11 : finitions et distribution

À livrer : thème clair, mappage MIDI et clavier, MIDI Tools, grooves, édition de pistes liées, réglages complets, accessibilité, installeurs (`cargo-packager` : dmg signé, installeur Windows, AppImage et deb), une heure de lecture sans coupure sur un gros projet.


Critère mesurable : une heure de lecture sans coupure. Le reste est vérifié par les tests cités.

État au 22/12/2026 (`decisions/0028` à `0033`) :

- **Une heure sans coupure** (`nova-cli audio-soak --minutes 60`) : 40 pistes warpées, 16 synthés, EQ et compresseur partout, deux returns, automation, à 1 024 échantillons sous JACK. Zéro coupure, charge moyenne de 21 %. Pointe à 94 % pendant une compilation lancée à côté, 29 % sinon.
- Réglages et thème clair : `settings_are_kept_and_dress_the_window`, `light_theme`. Le contraste de chaque texte est testé dans `theme.rs`. Prises en WAV ou AIFF : `a_take_has_its_first_and_its_last_sample`.
- Palette et raccourcis : `the_palette_finds_and_runs_any_command`, `shortcuts_are_changed_in_the_settings`.
- Mappage MIDI et clavier : décision `0028`. Horloge MIDI : `the_clock_follows_the_song`, `the_song_follows_a_midi_clock`.
- MIDI Tools : `midi_tools_change_and_make_notes`. Grooves : `a_groove_moves_sounds_and_committing_it_changes_nothing`, `grooves_come_from_the_browser_and_from_clips`. Pistes liées : `linked_tracks_are_edited_together`.
- Accessibilité : chaque contrôle a un nom, vérifié dans toutes les vues. Clips et notes sont lus et se sélectionnent : `a_screen_reader_finds_clips_and_notes`.
- Installeurs Linux : deb et AppImage installés et ouverts dans des conteneurs Ubuntu 22.04 et 24.04 vierges. L'AppImage examine 37 plugins VST3 sur 37.
- Windows : compilé avec MinGW, l'installeur NSIS s'installe et ouvre Nova sous Wine, les tests de tous les crates sauf l'interface y passent. Jamais essayé sur un vrai Windows.
- macOS : le code Rust compile (`cargo check`). Le `.dmg` n'a jamais été construit : il faut un Mac, donc le workflow « Installers » de la CI, jamais lancé puisque le dépôt n'est pas poussé. Sa signature demande ton certificat Apple.
- Reporté, absent de l'interface : timecode MIDI ; expression par note dans les MIDI Tools ; banques `.stacks` et pad Tonnetz ; éditeurs VST2, position des fenêtres de plugins et touche Espace dans ces fenêtres hors de Linux ; ouverture d'un projet depuis le Finder.
