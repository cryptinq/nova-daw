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

