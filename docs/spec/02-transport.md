# 2. Transport et tempo

## Marqueur d'insertion et lecture

- Un marqueur clignotant dans la piste fixe le point de départ. Cliquer dans une piste le déplace.
- `Espace` lit depuis ce marqueur, puis arrête. `Shift+Espace` reprend là où la lecture s'est arrêtée.
- Double-clic sur Stop, ou `Home`, ramène au début.
- Les champs de position (mesures, temps, doubles-croches) se glissent, se tapent et suivent les flèches. Les modifier déplace le marqueur.
- Une note MIDI commencée avant le point de départ est jouée. L'option se désactive.

## Zone de scrub

- Cliquer lance la lecture à cet endroit. Maintenir le bouton répète une tranche.
- La taille de la tranche et l'instant du saut suivent la quantification globale : aucune, 8, 4, 2 ou 1 mesure, puis de 1/2 à 1/32 avec triolets\*.
- Si les zones de scrub permanentes sont désactivées, il faut `Shift+clic`.

## Tempo

- Deux champs, entiers et centièmes. De 20 à 999 BPM\*.
- Tap : un clic par temps, effet immédiat. En option, quatre taps en 4/4 lancent la lecture.
- L'automation de tempo vit dans la lane de Main, paramètre « Song Tempo ». Un minimum et un maximum règlent l'échelle affichée, ainsi que la plage d'un contrôleur MIDI mappé au tempo.

## Signatures rythmiques

- Numérateur à un ou deux chiffres. Dénominateur 1, 2, 4, 8 ou 16.
- Un changement se place au marqueur d'insertion, sans aimantation à la grille. La ligne des signatures est masquée tant qu'il n'y en a pas.
- Un changement placé au milieu d'une mesure crée une mesure incomplète, hachurée dans la zone de scrub. Deux commandes la corrigent sur toutes les pistes : supprimer sa durée, ou insérer du temps pour la compléter.

## Boucle

- Bascule, début et longueur dans la barre de contrôle, plus une accolade dans la règle.
- `Ctrl/Cmd+L` pose l'accolade sur la sélection et active la boucle.
- Accolade sélectionnée : `←` `→` la déplacent d'un pas de grille, `↑` `↓` de sa propre longueur. Avec `Ctrl/Cmd`, `←` `→` changent sa longueur d'un pas, `↑` `↓` la doublent ou la divisent par deux.
- Tirer un bord change le début ou la fin. Tirer le corps la déplace. Cliquer dessus sélectionne tout son contenu.

## Punch

Deux bascules. Le punch-in commence au début de la boucle, le punch-out finit à sa fin. Hors de cette plage, rien n'est enregistré.

## Métronome et décompte

- Le menu du métronome règle le décompte (aucun, 1, 2 ou 4 mesures\*), la division, le son et « seulement pendant l'enregistrement ».
- La division « Auto » suit le dénominateur. Une division qui ne tombe pas juste dans la mesure est désactivée.
- Pendant le décompte, la position s'affiche en bleu, de −2.1.1 à 1.1.1 pour deux mesures.
- Son volume est celui de la pré-écoute.

## Suivi

Le mode Follow fait défiler la vue avec la lecture. Il se met en pause quand on édite, qu'on défile horizontalement ou qu'on clique dans la règle. Il reprend après un arrêt, une relance ou un clic dans la zone de scrub.

## Locators

- « Set » pose un repère à la position de lecture ou, à l'arrêt, au marqueur d'insertion ou au début de la sélection. Il devient « Delete » quand un repère est sélectionné.
- Un clic saute au repère, avec la quantification globale. Un double-clic à l'arrêt lance la lecture.
- Repère précédent et suivant, avec le début et la fin de l'arrangement au-delà du dernier.
- Un repère se glisse, se déplace aux flèches, se renomme et peut porter une note.
- Menu : boucler jusqu'au repère suivant, faire partir le morceau d'ici.

## Autres boutons de la barre

Armement de l'automation, réactivation de l'automation, overdub MIDI, Capture MIDI, mode Dessin, clavier MIDI d'ordinateur, mappage clavier et MIDI, charge CPU, tonalité et gamme du morceau.

