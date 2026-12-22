# Nova

DAW de bureau en Rust (Linux, macOS, Windows). Le comportement reproduit la vue Arrangement d'Ableton Live 12. L'interface est originale.

## Mission

Construis **Nova**, une application de bureau native en Rust pour Linux, macOS et Windows. C'est une station audio numérique dont le fonctionnement reproduit la vue Arrangement d'Ableton Live 12. Un utilisateur de Live doit y retrouver ses gestes, ses raccourcis et ses réflexes sans rien réapprendre. L'interface garde l'organisation de l'écran de Live, avec un dessin nouveau et plus moderne.

Dans la première version :

- vue Arrangement, Vue Clip, Vue Device, mixer et navigateur ;
- enregistrement et édition audio et MIDI, warp, automation, comping ;
- plugins VST3 et VST2, instruments et effets ;
- devices natifs essentiels, racks et macros ;
- projets, export, freeze et bounce.

Hors périmètre : Session View (lancement de clips, scènes, follow actions, crossfader), Max for Live, vidéo, Push, Link, séparation de stems, systèmes d'accordage, ARA, Audio Units, CLAP, import de fichiers `.als`. Le modèle de données doit quand même permettre d'ajouter la Session View plus tard.

## Règle de fidélité

1. `docs/spec/` décrit le comportement attendu. C'est la référence.
2. Si un point manque ou reste ambigu, lis le chapitre concerné du manuel officiel : `https://www.ableton.com/en/live-manual/12/<chapitre>/`. Ces pages sont très longues (plus de 130 000 caractères) : pose une question précise sur une section précise, sinon la réponse perd les détails.
3. N'invente pas un comportement et ne le remplace pas par l'habitude d'un autre DAW. S'il reste un doute après le manuel, choisis l'option la plus proche du texte du manuel et note ce choix dans `docs/decisions/`.
4. La référence est Live 12.4. Live 13 est en bêta : ignore ses nouveautés.
5. Reproduis le comportement, jamais les contenus d'Ableton : ni code, ni icônes, ni presets, ni sons, ni textes d'aide, ni logo, ni marque. Les devices natifs portent des noms génériques.

Un astérisque (\*) signale une valeur ou un raccourci écrit de mémoire : confirme-le dans le manuel avant de l'implémenter.

Chapitres utiles : `arrangement-view`, `tracks`, `clip-view`, `audio-clips-tempo-and-warping`, `editing-midi`, `midi-tools`, `using-grooves`, `routing-and-i-o`, `the-mixer`, `recording-new-clips`, `bounce-to-audio`, `comping`, `working-with-instruments-and-effects`, `using-plug-ins`, `instrument-drum-and-effect-racks`, `automation`, `clip-envelopes`, `working-with-the-browser`, `managing-files-and-sets`, `live-audio-effect-reference`, `live-midi-effect-reference`, `live-instrument-reference`, `midi-and-key-remote-control`, `live-keyboard-shortcuts`.

## Méthode de travail

- **Phases enchaînées.** `docs/plan.md` fixe l'ordre. Au début d'une phase, lis les specs qu'elle cite et découpe-la en tranches verticales testables.
- **Une tranche, un commit.** `cargo xtask check` doit être vert avant chaque commit.
- **Vérifie avec des preuves.** Audio : rendu hors ligne et mesures. Interface : PNG généré sans écran, que tu ouvres et regardes. Plugins : banc d'essai sur de vrais plugins. Ne dis jamais qu'une chose marche sans avoir lancé la vérification.
- **Rien de factice.** Pas de bouton sans fonction, pas de `todo!()` atteignable, pas de valeur simulée. Ce qui manque est absent de l'interface et listé dans `docs/plan.md`.
- **Lis le code des crates** dans `~/.cargo/registry/src` plutôt que de te fier à ta mémoire : plusieurs API ont changé en 2026.
- **Écarts.** Si une décision de `docs/architecture.md` ne tient pas, mesure-le, choisis une alternative et note-la dans `docs/decisions/` en dix lignes maximum, avec la mesure qui le prouve.
- **Fin de phase.** Mets à jour `docs/plan.md` et ajoute à `docs/a-tester.md` la commande de lancement et ce qui doit être testé à l'oreille et à la souris.
- **Langues.** Réponds-moi en français. Code, commentaires et commits en anglais. Textes de l'interface en anglais, avec le vocabulaire de Live, regroupés dans un seul module pour pouvoir les traduire.

### Étape 0

## Documents

- `docs/plan.md` : phases, critères d'acceptation, avancement. À lire au début de chaque session.
- `docs/architecture.md` : stack, licences, threads, modèle de données, pièges connus.
- `docs/design-ui.md` : mise en page, thème, composants.
- `docs/spec/` : comportement attendu, un fichier par domaine. Lire seulement ceux que la phase cite.
- `docs/decisions/` : décisions prises en route.
- `docs/a-tester.md` : essais à faire à la main, à la souris et à l'oreille.

## Commandes

- `cargo run --release -p nova-app`
- `cargo xtask check` : format, clippy sans avertissement, tests, licences
- `cargo xtask snap` : régénère les captures d'interface et liste celles qui changent
- `cargo xtask package` : installeurs du système courant, dans `target/package`
- `cargo run --release -p nova-cli -- audio-soak --minutes 60` : un gros morceau joué en silence, coupures comptées
- `cargo run --release -p nova-cli -- render projet.nova sortie.wav`
- `cargo run --release -p nova-cli -- plugins --smoke`

Sous Linux, toute commande `cargo` lourde (compilation, tests, bancs) passe par `tools/contained cargo …`. Elle tourne alors dans son propre cgroup, plafonné à 8 Go. Sinon, `systemd-oomd` tue le terminal avec elle quand la mémoire manque. `cargo xtask` le fait déjà.

## Règles non négociables

1. Thread audio : aucune allocation ni libération, aucun verrou bloquant, aucun appel système, aucun log, aucun panic. En debug, `assert_no_alloc` entoure le callback.
2. L'interface ne touche jamais l'état du moteur. Elle modifie le document, qui est compilé en plan de rendu.
3. Toute modification du document passe par l'historique et s'annule.
4. Les positions musicales sont des `Ticks` entiers. Aucune position en `f64` dans le document.
5. `unsafe` seulement dans `nova-plugins` et dans les modules SIMD, avec un commentaire `SAFETY`.
6. Un bug audio se corrige en commençant par un test de rendu hors ligne qui échoue.
7. Un raccourci clavier n'existe que dans la table `keymap`, jamais dans un widget.
8. Une couleur, une taille ou un espacement vient du thème, jamais d'une valeur écrite dans un widget.
9. Le comportement attendu est dans `docs/spec/`. En cas de doute, lire le manuel de Live 12, puis noter le choix fait dans `docs/decisions/`.

