# 8. Devices et racks

## 1. Vue Device

- La chaîne de la piste sélectionnée se lit de gauche à droite : effets MIDI, instrument, effets audio. Un dépôt interdit est refusé, un effet audio posé sur une piste MIDI va après l'instrument.
- Un petit vumètre sépare les devices, notes ou audio selon l'endroit.
- Barre de titre : activateur, nom, hot-swap, enregistrement de preset. Double-clic : replier.
- Déplacer par la barre de titre, copier avec `Ctrl` ou `Option`, y compris vers une autre piste.
- Supprimer, couper, coller, dupliquer comme dans le reste de l'application. Un device désactivé ne consomme pas de CPU.
- `Q`\* ouvre le hot-swap : le navigateur propose des remplaçants, chargés un à un sur place.
- Comparaison A/B : deux états par device, avec copie de l'un vers l'autre.
- Presets propres à Trame, plus un preset par défaut par device.

## 2. Latence

La compensation est active par défaut et se désactive dans les options. Une option réduit la latence des pistes en monitoring.

## 3. Racks

- Quatre types : effets MIDI, effets audio, instruments, percussions. `Ctrl/Cmd+G` regroupe les devices sélectionnés, `Ctrl/Cmd+Shift+G` défait un rack à une seule chaîne.
- Les chaînes sont parallèles : même entrée, traitement en série dans chaque chaîne, sorties additionnées.
- Chaque chaîne a activateur, solo, nom et couleur, plus volume et pan sauf dans un rack MIDI. Les racks s'imbriquent.
- **Zones**, avec fondu à chaque bord : touches (0 à 127), vélocité (1 à 127), sélecteur de chaîne (0 à 127). Un rack d'effets audio n'a que le sélecteur, un Drum Rack n'a pas de zones.
- Le fondu atténue la vélocité dans un rack MIDI, le volume dans les autres.
- « Auto Select » surligne les chaînes qui reçoivent un signal.
- Une chaîne se glisse hors du rack vers une autre piste.

### Macros

- Seize au maximum, huit affichées par défaut.
- Mode Map : cliquer un paramètre, puis le bouton Map d'une macro. Un tableau règle minimum et maximum. Minimum au-dessus du maximum inverse le sens.
- Un paramètre mappé n'est plus réglable directement.
- Tirage aléatoire des macros, avec exclusion possible (le volume l'est par défaut). Variations : enregistrer, rappeler, écraser, renommer.

### Drum Rack

- 128 pads, un par note, affichés par seize. Déposer un son sur un pad vide crée une chaîne avec un sampler. Plusieurs sons remplissent les pads suivants.
- Glisser un pad sur un autre les échange. Avec `Alt` (`Cmd`), les deux se superposent.
- Par chaîne : note reçue, note jouée, choke group (16), sends.
- Six chaînes de retour au maximum, propres au rack.
- `D` bascule entre le rack et le dernier pad.

## 4. Devices natifs

Lis la page de référence du device équivalent avant de coder chacun. Reproduis ses paramètres et ses plages, pas son apparence.

| Device | Équivalent Live | Priorité | Points essentiels |
|---|---|---|---|
| Utilitaire | Utility | 1 | Gain, balance, largeur, mono, mono des basses, polarité, choix de canal |
| EQ 8 bandes | EQ Eight | 1 | Huit bandes, huit types, stéréo, L/R ou M/S, écoute d'une bande, spectre |
| Compresseur | Compressor | 1 | Crête ou RMS, genou, anticipation, side-chain avec EQ, courbe et réduction affichées |
| Filtre | Auto Filter | 1 | Types et pentes, drive, LFO synchronisé, suiveur d'enveloppe, side-chain |
| Delay | Delay | 1 | Temps synchronisés ou en ms par côté, filtre, modulation, ping-pong, freeze |
| Réverbération | Reverb | 1 | Pré-délai, premières réflexions, taille, decay, amortissement, freeze |
| Saturation | Saturator | 1 | Plusieurs courbes, couleur, soft clip, suréchantillonnage |
| Limiteur | Limiter | 1 | Plafond, relâchement automatique, anticipation, crête vraie |
| Sampler simple | Simpler | 1 | Modes classique, one-shot et tranches, warp, filtre, enveloppes, LFO |
| Synthé soustractif | dans l'esprit de Drift | 1 | Deux oscillateurs et bruit, filtre, deux enveloppes, LFO, matrice de modulation |
| Arpégiateur, accord, gamme, hauteur, durée, vélocité, aléatoire | effets MIDI de Live | 1 | Tous les paramètres d'origine |
| Gate, Auto Pan, Chorus, Phaser, Redux, spectre, accordeur | idem | 2 | |

« Slice to New MIDI Track » découpe un clip audio par transitoires, marqueurs ou division, crée un Drum Rack avec un sampler par tranche et un clip MIDI qui les rejoue.

