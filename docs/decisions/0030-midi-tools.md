# 0030 — MIDI Tools

- Seize outils natifs, dont les deux que Live livre sous forme Max for Live (Velocity Shaper, Euclidean). Quantize garde son panneau. Le cœur (`note_gen`) est une table de réglages et une fonction pure par outil ; un test passe 200 réglages extrêmes à chacun.
- **Glissando et LFO** : le manuel les dit MPE. Nova n'a pas d'expression par note, donc ils écrivent dans les enveloppes du clip (Pitch Bend, Mod Wheel, Pressure). « Bend Range » doit valoir celle de l'instrument, 2 demi-tons par défaut.
- **Auto Apply** : tant que rien d'autre ne change, chaque réglage repart des notes d'origine. Le couper les rend. Ouvrir un panneau ne change rien.
- **Générer** : le manuel se contredit (remplacer, ou ajouter). Choix : ajouter, et remplacer seulement où les notes se recouvrent.
- Notes et temps sélectionnés à la fois : les notes sélectionnées priment, le temps sert de plage.
- Non précisé par le manuel, donc choisi ici : valeurs par défaut, plages manquantes, formes de « Pattern » (la première est la plus régulière, les autres sont des tirages fixes), accords de Stacks. « Density » de l'Euclidean est le nombre de notes du motif.
- Absents : banques d'accords `.stacks`, pad de Tonnetz (remplacé par un menu d'accords).
