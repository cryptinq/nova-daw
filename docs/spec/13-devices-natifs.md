# 13. Devices natifs et racks : détail

Relevé du manuel de Live 12 (`live-audio-effect-reference`, `live-midi-effect-reference`, `live-instrument-reference`, `instrument-drum-and-effect-racks`, `converting-audio-to-midi`), lu le 22/12/2026. Le manuel donne peu de plages : celles entre crochets sont des choix de Nova. Les valeurs par défaut sont aussi des choix, sauf mention « manuel ».

## Utilitaire

- Phase L et R. Channel Mode : Left, Right, Stereo, [Swap]. Width 0 à [400 %], ou Mid/Side de 100M à 100S. Width et Mid/Side désactivés en Left et Right.
- Mono. Bass Mono et sa fréquence, 50 à 500 Hz, avec écoute des graves seuls.
- Gain −inf à +35 dB. Balance. Mute. DC (coupe le continu).

## EQ 8 bandes

- Huit bandes par canal, activables. Types : coupe-bas 48 et 12 dB/oct, plateau bas, cloche, réjecteur, plateau haut, coupe-haut 12 et 48 dB/oct. Coupe-bas, réjecteur et coupe-haut n'ont pas de gain : le glissement vertical règle Q.
- Mode Stereo, L/R, M/S. En L/R et M/S, deux courbes : seule celle choisie par Edit se modifie.
- Fréquence [10 Hz à 22 kHz], gain [± 15 dB], Q [0,1 à 18]. `Alt+glisser` règle Q.
- Adaptive Q : Q monte avec le gain. Scale [−200 à 200 %] multiplie tous les gains. Gain de sortie [± 12 dB].
- Écoute (casque) : maintenir un point fait entendre sa bande seule. Analyse du spectre de sortie. Suréchantillonnage ×2 (menu).

## Compresseur

- Threshold [−70 à +6 dB], Ratio [1 à inf], Attack [0,01 à 1000 ms], Release [1 à 3000 ms], Auto Release, Knee [0 à 18 dB], Output [−36 à +36 dB], Makeup (indisponible avec un side-chain externe), Dry/Wet.
- Lookahead 0, 1 ou 10 ms. Modes Peak, RMS, Expand (ratio 1 à 1 : rien). Enveloppe Lin ou Log : en Log, les crêtes très compressées se relâchent plus vite.
- Side-chain externe : source, gain, mélange, écoute. EQ du side-chain : type, fréquence, Q, [gain].
- Vues : réduite, courbe de transfert (genou visible), activité (entrée, réduction, sortie).

## Filtre

- Types : passe-bas, passe-haut, passe-bande, réjecteur, Morph (12 ou 24 dB/oct). Freq, Res, Morph. Circuits : SVF propre, et [un circuit saturé] pour les autres. Drive avant le filtre. DJ, Comb, Vowel, Resampling et Notch+LP : reportés.
- LFO : quantité, fréquence en Hz ou synchronisée, formes sinus, triangle, scie haut, scie bas, carré, aléatoire tenu, errant. Phase (0 à 180° entre les canaux) ou Spin (écart de vitesse). Offset actif seulement synchronisé.
- Suiveur : Attack, Release, quantité positive ou négative. Side-chain externe. Soft clip de sortie, Output, Dry/Wet.

## Delay

- Par canal : Sync (1 à [16] doubles croches) avec Offset [± 33 %], ou temps de 1 ms à 5 s. Stereo Link (l'offset reste indépendant).
- Feedback [0 à 95 %], par canal, sans croisement. Freeze : le tampon tourne, l'entrée est ignorée.
- Filtre passe-bande avant la ligne : Freq [50 Hz à 18 kHz], Width [0,5 à 9 octaves].
- LFO : Rate, forme, quantité sur le temps et sur le filtre.
- Changement de temps : Repitch (défaut, manuel), Fade, Jump. Ping Pong. Dry/Wet, [à puissance égale en option].

## Réverbération

- Predelay [0,5 à 250 ms]. Filtre d'entrée coupe-bas et coupe-haut, chacun débrayable. Premières réflexions : Spin (quantité, vitesse, débrayable), Shape.
- Diffusion : plateaux haut et bas du decay, débrayables ; Diffusion et Scale. Chorus : quantité et vitesse.
- Size [0,22 à 500], Smooth None, Slow, Fast. Decay : temps jusqu'à −60 dB (manuel) [200 ms à 60 s]. Freeze, Flat (ignore les plateaux), Cut (coupe l'entrée). Stereo 0 à 120° (manuel). Density Sparse à High.
- Reflect et Diffuse [−30 à +6 dB]. Dry/Wet.

## Saturation

- Courbes : Analog Clip, Soft Sine, Bass Shaper (seuil 0 à −50 dB, manuel), Medium Curve, Hard Curve, Sinoid Fold, Digital Clip, Waveshaper (Drive, Curve, Depth, Linear, Damp, Period).
- Drive [−36 à +36 dB], Post Clip [aucun], Soft Clip, Hard Clip, Output [−36 à 0 dB], Dry/Wet. Suréchantillonnage. Filtre DC d'entrée.
- Color : un EQ avant la courbe, son inverse après. Amt Lo et Amt Hi [± 36 dB... affiché en %], Freq, Width.

## Limiteur

- Input Gain [± 36 dB], Ceiling [−24 à 0 dB, défaut −0,3]. Maximize : Ceiling devient un seuil compensé, Input Gain devient la sortie.
- Link 0 à 100 %. Release [0,01 ms à 3 s], Auto. Lookahead 1,5, 3 ou 6 ms (manuel). Modes Standard (défaut, manuel), Soft Clip, True Peak. Routage L/R ou M/S.

## Effets MIDI

- **Arpégiateur** : styles Up, Down, UpDown, DownUp, Up & Down, Down & Up, Converge, Diverge, Con & Diverge, Pinky, Thumb, Play Order, Chord Trigger, Random, Random Other, Random Once. Vitesse en ms ou en divisions. Gate [1 à 200 %]. Hold. Offset. Transposition : Distance et Steps, [clé]. Retrigger Off, Note, Beat (intervalle). Repeats, infini par défaut (manuel). Vélocité : Decay, Target, Retrigger.
- **Accord** : six Shift ± 36 (un doublon est inactif), vélocité 1 à 200 %, chance 0 à 100 %. Strum ± 400 ms, Tension, Crescendo.
- **Durée** : déclenché par Note On ou Note Off. Length en ms ou en divisions, Gate en % de Length. En Note Off : vélocité de relâchement, Decay Time, Key Scale (centre C3). Latch.
- **Hauteur** : Pitch ± 128 demi-tons, Step Up et Down de Step Width 1 à 48. Lowest et Range ; hors plage : Block, Fold, Limit.
- **Aléatoire** : Chance, Choices 1 à 24, Interval [1 à 24], Mode Random ou Alt, Sign Add, Sub, Bi. Choix possibles = Choices × Interval. Défauts Random et Add (manuel).
- **Gamme** : grille 13 × 13, Base, gamme, Transpose ± 36, Lowest et Range, Fold (repli au-delà de six demi-tons). Une case vide supprime la note.
- **Vélocité** : agit sur Note On, Note Off ou les deux. Lowest et Range en entrée, Out Low et Out Hi en sortie. Clip, Gate, Fixed (Out Hi partout). Random, Drive, Compand.
- Tous suivent la gamme du clip avec « Use Current Scale » (reporté si la gamme n'est pas connue du moteur).

## Sampler simple

- Modes Classic (polyphonique, ADSR, boucle), One-Shot (mono, sans boucle, échantillon entier), Slicing.
- Start et Length en % de la région, Loop en %, Fade (indisponible avec warp), Snap, Gain, Voices, Retrig (la note tenue est coupée si la même est rejouée).
- One-Shot : Trigger ou Gate, Fade In, Fade Out.
- Slicing : transitoires (sensibilité, 64 tranches au plus), division, régions, manuel. Lecture Mono, Poly, Thru.
- Filtre LP, HP, BP, Notch, Morph, 12 ou 24 dB, Drive. Modulé par vélocité, touche, enveloppe, LFO.
- Trois ADSR : volume, filtre, hauteur, les deux dernières avec quantité. Boucle de l'enveloppe de volume : None, Loop, Beat, Sync, Trigger.
- LFO : sinus, carré, triangle, scie bas, scie haut, aléatoire ; 0,01 à 30 Hz ou synchronisé ; Attack, Retrig, Offset, Key ; vers volume, hauteur, pan, filtre.
- Pan, Spread, Volume, Vel > Vol, Random > Pan, Transpose ± 48, Detune ± 50 cents, molette ± 5 demi-tons (manuel), Glide ou Portamento. Note d'origine C3.

## Synthé soustractif

- Osc 1 : Sine, Triangle, Shark Tooth, Saturated, Saw, Pulse, Rectangle, avec Shape modulable. Osc 2 : Sine, Triangle, Saturated, Saw, Rectangle, avec Detune. Bruit blanc. Gains à −6 dB par défaut (manuel) ; chacun passe ou non par le filtre. Retrig.
- Filtre passe-bas I (12 dB) ou II (24 dB), Freq, Res, Key 0 à 1, deux modulations. Passe-haut : fréquence seule.
- Env 1 : amplitude. Env 2 : libre, ou cyclique (Tilt, Hold, vitesse). LFO à neuf formes, dont enveloppe linéaire et exponentielle ; Rate, Ratio, Time, Sync.
- Sources : Env 1, Env 2, LFO, Key, Velocity, Modwheel, Pressure, Slide. Trois routages libres vers : gains, Osc 1 Shape, Osc 2 Detune, bruit, LP Freq, LP Res, HP Freq, LFO Rate, Cyc Rate, volume. Hauteur : deux sources.
- Voix : Poly, Mono (épaisseur), Stereo (largeur), Unison (force). 4 à 32 voix. Drift, Legato, Glide, Transpose ± 48, Vel > Vol, amplitude de molette.

## Racks

- Rack d'effets MIDI, d'effets audio, d'instruments, Drum Rack. Grouper choisit le type qui convient ; « Group to Drum Rack » est dans le menu. Grouper dans un rack l'imbrique. Dégrouper : une seule chaîne.
- Ordre des zones : touches, vélocité, sélecteur. Les fondus de touches et de vélocité atténuent la vélocité. Ceux du sélecteur : la vélocité dans un rack MIDI, le volume de sortie ailleurs. Sans fondu, la fin des effets s'entend encore.
- Le sélecteur ne filtre que les notes, sauf « Chain Selector Filters MIDI Ctrl ». Défaut d'une chaîne : largeur 1, valeur 0.
- Macros : le nom vient du paramètre s'il est seul, sinon « Macro 3 » et une échelle 0 à 127. Un paramètre mappé est grisé mais reste modulable par les clips. « Rand » tire toutes les macros mappées sauf celles exclues. Variations : créer, lancer, écraser, renommer, dupliquer, effacer ; une macro peut en être exclue.
- Drum Rack : note reçue (une, ou « All Notes » qui désactive note jouée et choke), note jouée, 16 choke groups, écoute. Sends après fader. Six retours au plus. Une chaîne a la même note qu'une autre : le pad dit « Multi » et joue les deux. Glisser un pad sur un autre échange les notes ; avec `Alt`, les réunit dans un rack imbriqué.
- Déposer un son sur un pad occupé ne remplace que le sampler.

## Slice to New MIDI Track

- Menu du clip ou menu Create. Division, transitoires ou marqueurs ; « Preserve Warped Timing ». Refusé au-delà de 128 tranches.
- Crée une piste MIDI, un clip avec une note par tranche en montant, un Drum Rack avec un sampler par tranche et des macros sur les enveloppes.
