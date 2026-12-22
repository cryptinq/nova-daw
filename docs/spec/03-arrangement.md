# 3. Arrangement

## Navigation

- **Vue d'ensemble et règle des temps** : glisser horizontalement défile, glisser verticalement zoome. Double-clic dans la vue d'ensemble : tout afficher. Double-clic dans la règle : zoomer sur la sélection, ou tout afficher.
- `Ctrl/Cmd+molette` zoome. `Ctrl+Alt+glisser` (`Cmd+Option`) déplace la vue. `+` et `−` zooment autour de la sélection.
- `Z` zoome sur la sélection, `X` revient au zoom précédent, `H` ajuste la hauteur des pistes, `W` la largeur du morceau.
- `Alt/Option+molette` sur une piste change sa hauteur. `U` la déplie, `Alt/Option+U` les déplie toutes.
- Un curseur agrandit les formes d'onde à l'écran sans changer le gain.

## Modèle de sélection

Toute sélection est une plage de temps sur un ensemble de lanes. C'est la règle qui rend Live cohérent, applique-la partout.

- Cliquer la barre de titre d'un clip le sélectionne avec sa plage de temps.
- Glisser dans le fond ou dans le contenu d'un clip sélectionne une plage.
- `Shift+clic` et `Shift+flèches` étendent la sélection, y compris à d'autres pistes.
- `Ctrl` (Windows, Linux) ou `Option` (macOS) avec `←` `→` amène le marqueur au prochain bord de clip ou repère.
- Copier, couper, dupliquer et supprimer agissent sur la plage exacte, automation comprise, et coupent les clips à ses bords.

## Déplacer et redimensionner

- Un clip se déplace par sa barre de titre et se redimensionne par ses bords. Son contenu ne sert pas à le déplacer.
- Il s'aimante à la grille, aux bords des autres clips, aux repères et aux changements de signature.
- `Alt` (Windows, Linux) ou `Cmd` (macOS) suspend l'aimantation, ou l'active si la grille est coupée.
- `Ctrl` ou `Option` pendant le glissement copie.
- Un clip déposé sur un autre remplace la partie couverte. Il n'y a jamais de chevauchement dans une lane.
- Étendre un clip en boucle répète la boucle, avec un repère à chaque tour. Un clip audio sans boucle ne dépasse pas son fichier. Un clip MIDI s'étend dans le vide.
- `Ctrl+Shift+glisser` (`Shift+Option`) fait glisser le contenu à l'intérieur du clip. Ajouter `Alt` (`Cmd`) coupe l'aimantation.
- `Shift+glisser` un bord de clip audio warpé l'étire dans le temps.

## Édition

| Commande | Effet |
|---|---|
| Split | Coupe au marqueur, ou isole la sélection |
| Consolidate | Fusionne la sélection en un clip par piste. L'audio produit un nouveau fichier avec gain, warp, hauteur et enveloppes de clip, sans les effets ni le mixer |
| Duplicate | Copie la sélection juste après elle |
| Reverse | Inverse une sélection audio, sur un ou plusieurs clips |
| Deactivate | Rend le clip muet et grisé |
| Crop | Réduit le clip à la sélection ou à sa partie jouée |

Commandes de temps, sur toutes les pistes et avec les changements de signature : couper, coller, dupliquer et supprimer du temps, insérer du silence.

## Grille

- Adaptative au zoom ou fixe. `Ctrl/Cmd+1` resserre, `2` élargit, `3` bascule les triolets, `4` l'aimantation, `5` le mode fixe ou adaptatif.
- Le pas courant s'affiche en bas à droite, au-dessus de la règle en minutes.
- Mode adaptatif : cinq densités, de très large à très étroite\*. Mode fixe : de 8 mesures à 1/32\*.

## Fondus

- Des poignées apparaissent au survol des bords d'un clip audio, si la piste est assez haute : début ou fin du fondu, et courbure.
- Tirer une poignée au-delà du bord voisin crée un fondu enchaîné. `Ctrl+Alt+F` (`Cmd+Option+F`) en crée un sur la sélection.
- L'option « Create Fades on Clip Edges » pose 4 ms sur chaque bord et entre deux clips voisins. Supprimer un fondu revient alors à 4 ms.
- Deux fondus d'un même clip ne se chevauchent pas et ne franchissent pas la limite de boucle. Un pointillé montre cette limite.
- Un fondu appartient au clip, pas à l'automation. En mode Automation, maintenir `F` affiche les poignées.

## Pistes

- Audio, MIDI, Group, Return, Main. Les returns et Main restent en bas.
- Déposer un instrument ou un effet MIDI sous les pistes crée une piste MIDI. Un effet audio crée une piste audio.
- Un groupe se replie et montre alors un résumé des clips qu'il contient. Il a son mixer et sa chaîne de devices.
- Le nom suit le premier contenu déposé tant qu'il n'a pas été changé. Un `#` dans le nom affiche le numéro de la piste\*.
- `0` désactive la piste sélectionnée.

## Pistes liées (phase 11)

Des pistes liées partagent déplacement, taille, sélection, commandes de temps, coupe, consolidation, fondus, arm et take lanes. Une piste n'appartient qu'à un seul lien.

