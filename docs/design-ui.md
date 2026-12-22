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

Deux thèmes, sombre par défaut, clair en phase 11. Le décor est neutre parce que la couleur appartient aux pistes et aux clips.

| Jeton | Sombre | Clair | Usage |
|---|---|---|---|
| `window` | `#17181B` | `#E6E7E9` | Fond |
| `lane` | `#111215` | `#F7F7F8` | Lanes, éditeurs |
| `panel` | `#1E2024` | `#EFF0F2` | Panneaux |
| `raised` | `#292C31` | `#FFFFFF` | Devices, menus |
| `text` | `#ECEDEF` | `#1B1D21` | Texte principal |
| `text2` | `#A9AEB6` | `#4A505A` | Texte secondaire |
| `text3` | `#8E949D` | `#5F6670` | Graduations, unités |
| `accent` | `#F2C14E` | `#8A5A00` | Sélection, bouton actif, focus |
| `play` | `#5FD38D` | `#17703D` | Lecture |
| `rec` | `#FF5D5D` | `#C02A2A` | Enregistrement, arm |
| `solo` | `#6FA8FF` | `#2459BD` | Solo |
| `automation` | `#FF8A7A` | `#B8392B` | Enveloppes |

Couleurs de pistes : 24 teintes OKLCH, luminosité 0,76, chroma 0,12, une tous les 15°. Texte sombre par-dessus.

- **Police** : Inter pour l'interface, JetBrains Mono pour les nombres, qui ne doivent pas bouger quand ils défilent. Tailles 11, 12 et 13.
- **Espacement** : multiples de 4 px. Rayon de 4 px pour les clips et boutons, 6 px pour les devices.
- **Relief** : trois niveaux de fond et des filets d'un pixel. Une ombre seulement pour ce qui flotte (menus, infobulles, éléments glissés). Ni dégradé décoratif ni halo.
- **Mouvement** : 100 ms pour ouvrir ou fermer un panneau. Rien d'animé sur le contenu musical. Un réglage coupe toutes les animations.
- **Icônes** : Phosphor. Les lettres familières restent (S pour solo).

## Composants à construire d'abord

Champ numérique, potentiomètre avec arc de valeur, fader avec vumètre, bouton bascule, menu de choix, en-tête de piste, clip, règle, lane d'enveloppe, carte de device. Chacun a ses états normal, survolé, actif, désactivé, automatisé et automation suspendue.

## Contrôle visuel

- Chaque vue et chaque composant a une capture `egui_kittest`, en échelle 1 et 2.
- Après un changement d'interface, ouvre le PNG et vérifie : textes coupés, alignements, contraste, éléments qui se chevauchent, états illisibles.
- Chaque contrôle a un nom accessible. `egui_kittest` échoue sinon.
- La CI compare les captures sous Linux seulement, toujours avec le même pilote logiciel.

