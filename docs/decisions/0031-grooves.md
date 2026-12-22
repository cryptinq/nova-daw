# 0031 — Grooves

- Un groove agit quand le plan est compilé : les clips concernés sont remplacés par ce que « Commit » écrirait. Le rendu d'un groove joué et celui du groove écrit sont identiques au bit près (test sur Beats, Re-Pitch et Complex).
- **Audio** : marqueurs de warp sur le son le plus proche de chaque ligne de la base ; vélocité positive → enveloppe de volume du clip, qui remplace celle du clip (texte du manuel, Clip View 9.2.3).
- **Entre deux lignes** de la base, les notes suivent les deux : leur ordre est gardé.
- **Random** : au plus un quart de la base, différent pour chaque note, identique à chaque lecture. Le manuel ne donne pas d'échelle.
- **Velocity** : l'écart à la moyenne du groove, ajouté à chaque note.
- Une note qui commence avec le clip ou sa boucle n'en sort pas.
- **Arpégiateur** : Straight, Swing 8, 16, 32 ; à 100 % une double sur deux tombe sur le triolet. Le manuel ne liste pas ces choix.
- Fournis : « Straight » et 18 swings calculés. Aucun groove de Live. Les nôtres s'enregistrent en `.novagroove`.
- « Consolidate » écrit d'abord le groove des clips MIDI, pour garder le même son.
