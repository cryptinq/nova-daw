# 0023 — Drum Rack et découpe en tranches

Date : 22/12/2026.

- **Nouvelle chaîne** : elle prend le premier pad libre à partir de C1. Le manuel ne donne pas de valeur par défaut. Une copie prend le pad libre suivant.
- **Son déposé** : le sampler est en mode One-Shot, le coup sonne en entier quelle que soit la durée de la note.
- **Pads réunis** (`Alt`) : les chaînes gardent volume, panoramique et zones dans un rack d'instruments imbriqué. Note jouée, choke et sends sont ceux du pad d'arrivée.
- **`D`** : passe du rack à son dernier pad et retour. Le manuel ne le décrit qu'avec le Hot-Swap, qui arrive avec le navigateur.
- **Partie découpée** : ce que le clip joue avant de se répéter. Le manuel ne le dit pas.
- **« Preserve Warped Timing »** : le sampler n'a pas de warp. Le clip est donc rendu dans un fichier, puis coupé. Sans l'option, le fichier d'origine est coupé et les notes durent ce que durent ses échantillons.
- **Mesure** : hors des 2 ms de fondu à la fin de chaque tranche, le résultat est identique au clip, au bit près (`nova-engine/tests/slice.rs`).
- **Absents** : liste de presets de découpe (les macros sont attaque, decay, sustain, release), sortie d'un retour vers ceux du morceau, extraction d'une chaîne avec ses notes.
