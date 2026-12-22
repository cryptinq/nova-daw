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

