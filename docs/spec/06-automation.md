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

