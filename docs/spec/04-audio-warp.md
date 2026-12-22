# 4. Clips audio et warp

## 1. Import

- Formats : WAV, AIFF, FLAC, MP3, AAC, ALAC, Ogg Vorbis. Par glisser-déposer depuis le navigateur ou le système.
- Le fichier est analysé une fois (crêtes, transitoires, tempo). Le résultat est gardé dans un fichier d'analyse à côté de l'original ou dans le cache.
- Le clip apparaît tout de suite. L'édition et la lecture attendent la fin de l'analyse.

## 2. Vue Clip, panneau audio

- Nom, couleur, activateur. Le clip prend par défaut le nom du fichier et la couleur de la piste. Le renommer ne renomme pas le fichier.
- Début, fin, boucle, position et longueur de boucle, avec boutons « Set » à la position de lecture.
- La lecture part toujours du marqueur de début, même hors de la boucle : un clip peut jouer une introduction puis boucler.
- Warp actif : positions en mesures et temps. Warp inactif : en minutes et secondes, et la boucle est indisponible.
- Gain jusqu'à +24 dB\*, transposition ± 48 demi-tons\*, ajustement fin ± 50 cents\*.
- Inverser, rogner, remplacer le fichier (les marqueurs sont gardés seulement si la longueur est identique), enregistrer les réglages par défaut du fichier.
- Haute qualité (interpolation) et RAM (fichier entier en mémoire).
- Plusieurs clips sélectionnés : les champs communs s'éditent ensemble, les valeurs différentes s'affichent en plage.

## 3. Éditeur d'échantillon

- Glisser verticalement dans la règle zoome, horizontalement défile. Sélectionner une plage dans l'arrangement zoome aussi la Vue Clip dessus.
- Mêmes règles que l'arrangement pour la boucle, le suivi et le scrub.

## 4. Règles de warp à l'import

- **Court ou long** : le manuel ne donne pas de seuil. Choix de Trame : long au-delà de 30 s, réglable.
- **Courts**, réglage « Auto » par défaut : un son isolé reste non warpé. Une boucle est supposée durer 1, 2, 4, 8 ou 16 mesures. Choisis la durée qui donne un tempo plausible, au plus près de celui du projet, et pose un marqueur au début et un à la fin.
- Autres réglages : one-shot sans warp, one-shot warpé, boucle warpée.
- **Longs**, auto-warp actif par défaut : suivi du tempo avec un marqueur au premier temps de chaque mesure. Si l'option est coupée, import sans warp.
- Boutons ×2 et ÷2 pour corriger un tempo estimé au double ou à la moitié. Le champ BPM accepte une valeur exacte.

## 5. Marqueurs

- Les transitoires détectés sont de petits repères gris. Les survoler propose un pseudo-marqueur, que le double-clic ou le glissement transforme en vrai marqueur.
- Double-clic dans la moitié haute, ou `Ctrl/Cmd+I`, crée un marqueur. Sur une sélection, `Ctrl/Cmd+I` en crée sur chaque transitoire.
- Déplacer un marqueur étire le son entre ses deux voisins. S'il n'y en a aucun après lui, c'est le tempo du clip qui change.
- `Ctrl/Cmd` en créant un marqueur en ajoute aussi sur les transitoires voisins, pour les protéger.
- `Shift+glisser` déplace la forme d'onde sous le marqueur. `Ctrl/Cmd+clic` en sélectionne plusieurs.
- Double-clic ou `Suppr` l'efface. `Ctrl/Cmd+Shift+I` ajoute un transitoire.
- Un changement sur un clip s'applique aux autres clips sélectionnés de même longueur.

Menu contextuel : warper à partir d'ici, à partir d'ici avec le tempo du projet comme départ, à partir d'ici sans variation, à partir d'ici au BPM du projet, fixer 1.1.1 ici, warper la sélection comme une boucle de N mesures. Ces commandes ne touchent jamais les marqueurs à gauche.

## 6. Modes

| Mode | Pour | Principe | Paramètres |
|---|---|---|---|
| Beats | Percussions, boucles rythmiques | Découpe aux transitoires, chaque tranche jouée à vitesse normale | Preserve : transitoires ou division fixe. Remplissage : aucun, en avant, aller-retour. Enveloppe 0 à 100 |
| Tones | Voix, basse, instrument seul | Grains calés sur la hauteur | Taille de grain |
| Texture | Nappes, bruits | Grains de taille fixe | Taille de grain, fluctuation |
| Re-Pitch | Effet platine | La hauteur suit la vitesse | Transposition désactivée |
| Complex | Morceaux entiers | Spectral | aucun |
| Complex Pro | Idem, plus soigné | Spectral avec formants | Formants, enveloppe (128 par défaut) |

- En mode Beats, quand une tranche est trop courte pour l'espace à remplir, elle est suivie de silence, bouclée depuis un passage par zéro vers son milieu, ou jouée en aller-retour depuis ce point. L'enveloppe à 100 ne fait aucun fondu, une valeur basse raccourcit chaque tranche.
- Complex utilise `signalsmith-stretch`, Complex Pro y ajoute la correction de formants.
- Mode par défaut : Beats.

## 7. Quantification et tempo maître

- `Ctrl/Cmd+U` amène chaque transitoire sur la grille. Une quantité en pourcentage permet un résultat partiel.
- Bascule Lead et Follow : un clip en Lead joue sans warp et impose son tempo au morceau. L'automation de tempo est alors générée et en lecture seule. Si plusieurs clips Lead jouent, celui de la piste la plus basse l'emporte.

