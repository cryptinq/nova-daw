# Interface

Le principe : la carte de Live, avec un autre dessin. Un habitué doit savoir où regarder dès la première seconde. Ce qui change est la lisibilité, la hiérarchie et la fluidité.

## Mise en page

```
┌ Barre de contrôle : tempo · signature · métronome │ position · lecture · stop · rec │ boucle · punch │ modes · CPU ┐
├──────────────┬─────────────────────────────────────────────────────────────┬───────────────────────────────────────┤
│ Navigateur   │ Vue d'ensemble                                              │ En-têtes de pistes, à droite          │
│              ├─────────────────────────────────────────────────────────────┤ comme dans Live                       │
│ recherche    │ Règle des temps · signatures · zone de scrub et locators    │                                       │
│ filtres      ├─────────────────────────────────────────────────────────────┤ nom · activateur · solo · arm         │
│ catégories   │ Pistes : clips, take lanes, lanes d'automation              │ volume · pan · sends · entrées        │
│ lieux        │                                                             │ et sorties · vumètre                  │
│ résultats    ├─────────────────────────────────────────────────────────────┤                                       │
│ pré-écoute   │ Returns, puis Main, fixés en bas                            │                                       │
│              ├─────────────────────────────────────────────────────────────┤                                       │
│              │ Règle en minutes et secondes                                │                                       │
│              ├─────────────────────────────────────────────────────────────┴───────────────────────────────────────┤
│              │ Mixer (repliable)                                                                                   │
├──────────────┼─────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ Vue Info     │ Vue Clip et Vue Device, repliables, affichables ensemble                                            │
├──────────────┴─────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ Barre d'état : valeur survolée · tâches de fond                                       bascules Clip, Device, Mixer │
└────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┘
```

Tous les panneaux se redimensionnent à la souris et se replient. Leur état est enregistré dans le projet.

## Ce qui est plus moderne que Live

- Les en-têtes de pistes montrent peu quand la piste est basse (nom, activateur, solo, arm) et davantage à mesure qu'elle grandit.
- Les formes d'onde ont deux tons, crête et RMS, et restent nettes à tous les zooms.
- Zoom et défilement continus au trackpad, avec pincement, centrés sur le pointeur.
- Le navigateur part de la recherche, avec des filtres par étiquettes et une forme d'onde de pré-écoute.
- Une palette de commandes (`Ctrl/Cmd+Shift+P`) cherche dans toutes les actions et affiche leur raccourci.
- Chaque infobulle affiche le raccourci de l'action.
- L'interface se met à l'échelle de 75 à 200 %.

## Thème

Deux thèmes, sombre par défaut, et ceux de l’utilisateur (0037). Le décor est neutre parce que la couleur appartient aux pistes : la même teinte relie un clip, son en-tête, sa tranche de mixer, son fader et les molettes de ses devices.

| Jeton | Sombre | Clair | Usage |
|---|---|---|---|
| `window` | `#08090B` | `#D9DBE1` | Fond, visible entre les panneaux |
| `lane` | `#101114` | `#F8F8FA` | Lanes, éditeurs |
| `panel` | `#17181C` | `#EDEEF2` | Panneaux |
| `raised` | `#1E1F24` | `#FFFFFF` | Devices, menus |
| `control` | `#282A31` | `#E0E2E8` | Boutons et champs |
| `text` | `#EDEEF2` | `#181A20` | Texte principal |
| `text2` | `#A8ABB6` | `#484C57` | Texte secondaire |
| `text3` | `#8B8E9A` | `#595D69` | Graduations, unités |
| `accent` | `#93A1FF` | `#4450C8` | Focus, onglet et bouton actifs |
| `play` | `#4ADE80` | `#17703D` | Lecture |
| `rec` | `#FF5C62` | `#C02A2A` | Enregistrement, arm |
| `solo` | `#F6C453` | `#8A5A00` | Solo |
| `automation` | `#FF8A7A` | `#B8392B` | Enveloppes |

Couleurs de pistes : 24 teintes OKLCH, luminosité 0,76, chroma 0,135, une tous les 15°. Texte sombre par-dessus.

- **Police** : Inter Medium pour l'interface, Inter SemiBold pour les noms et les titres. Les nombres prennent les chiffres tabulaires d'Inter (`NovaDigits.ttf`) : ils ne bougent pas quand ils défilent. Tailles 9 (échelles), 11, 12, 13, et 16 pour la position.
- **Panneaux** : rayon de 10 px, séparés par le fond. Aucun filet entre deux panneaux.
- **Contrôles** : un fond, pas de contour. Le contour ne dit qu'une chose, le focus. Dans la barre de contrôle, les boutons d'un même groupe partagent une capsule.
- **État actif** : teinte légère de la couleur pour un bouton ordinaire ; couleur pleine seulement pour l'activateur, le solo et l'arm d'une piste ; interrupteur pour un device ou un paramètre marche/arrêt.
- **Clips** : corps à la couleur de la piste, contenu sombre. Un clip sélectionné pâlit et prend un contour.
- **Paramètres de device** : molette, nom, valeur dans la couleur de la piste.
- **Espacement** : multiples de 4 px. Rayon de 4 px pour les clips, 6 px pour les boutons, 10 px pour les devices.
- **Relief** : une ombre sous ce qui se manipule (molettes, faders) et ce qui flotte (menus, fenêtres). Ni dégradé décoratif ni halo.
- **Mouvement** : 100 ms pour ouvrir ou fermer un panneau, ou basculer un interrupteur. Rien d'animé sur le contenu musical. Un réglage coupe toutes les animations.
- **Icônes** : Phosphor, pleines pour le transport. Les lettres familières restent (S pour solo).

## Composants à construire d'abord

Champ numérique, potentiomètre avec arc de valeur, fader avec vumètre, bouton bascule, menu de choix, en-tête de piste, clip, règle, lane d'enveloppe, carte de device. Chacun a ses états normal, survolé, actif, désactivé, automatisé et automation suspendue.

## Contrôle visuel

- Chaque vue et chaque composant a une capture `egui_kittest`, en échelle 1 et 2.
- Après un changement d'interface, ouvre le PNG et vérifie : textes coupés, alignements, contraste, éléments qui se chevauchent, états illisibles.
- Chaque contrôle a un nom accessible. `egui_kittest` échoue sinon.
- La CI compare les captures sous Linux seulement, toujours avec le même pilote logiciel.

