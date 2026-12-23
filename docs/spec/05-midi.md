# 5. MIDI

## Éditeur de notes

- Grille avec règle des temps en haut et clavier à gauche. Sur un Drum Rack, le clavier affiche les pads.
- Sous la grille : lanes de vélocité (visible par défaut), de probabilité et de vélocité de relâchement, redimensionnables.
- Glisser verticalement dans la règle zoome le temps. Glisser horizontalement sur le clavier change la hauteur des touches. `Alt/Option+molette` zoome aussi en hauteur.
- `Page préc./suiv.` défile d'une octave. `Z` zoome sur la sélection, `X` sur tout le clip.
- `Ctrl+Alt+E` (`Cmd+Option+E`) agrandit la Vue Clip au maximum.

## Créer un clip

Double-clic sous les pistes : nouvelle piste MIDI (0037). Double-clic sur une piste MIDI, ou `Ctrl/Cmd+Shift+M` sur une sélection. Un clip MIDI est en boucle par défaut.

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

