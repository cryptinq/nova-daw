# 7. Mixer et routing

## Tranche

- Fader jusqu'à +6 dB\*, vumètre crête et RMS superposés, crête chiffrée cliquable pour la remettre à zéro.
- Une piste peut dépasser 0 dB sans saturer. Seules la sortie physique, Main et l'export écrêtent, et leur vumètre passe au rouge.
- Pan stéréo, ou pan séparé gauche et droite par le menu contextuel. Double-clic : retour au centre.
- Activateur (coupe la sortie), solo, arm.
- Retard de piste en millisecondes ou en échantillons, positif ou négatif.
- Indicateur de charge CPU à six segments par piste.
- Chaque section se montre ou se cache : entrées et sorties, sends, returns, retard, CPU. Les mêmes contrôles existent dans les en-têtes de l'arrangement et partagent leurs valeurs.

## Solo et arm

- Un seul solo à la fois, sauf avec `Ctrl/Cmd` ou si l'option « Exclusive » est coupée. Même règle pour l'arm.
- Le solo laisse audibles les pistes qui alimentent la piste écoutée, et celles qu'elle alimente. L'option « Solo in Place » garde aussi les returns.
- Avec l'arm exclusif, déposer un instrument sur une piste MIDI vide l'arme.

## Sends et returns

- Douze returns au maximum, nommés A, B, C.
- Un bouton Pre/Post par return, valable pour toutes les pistes. Post par défaut : le send est pris après le mixer. Pre : il ne dépend ni du volume, ni du pan, ni de l'activateur.
- Les sends d'un return vers un return sont désactivés par défaut, pour éviter les boucles.

## Groupes

Les pistes d'un groupe sortent dans le groupe, qui a sa chaîne et sa tranche. Un groupe peut en contenir d'autres.

## Entrées

- Deux menus par piste, type puis canal : entrée externe, autre piste, Main (« Resampling »), aucune. Pour le MIDI : tous les ports, un port, une piste, puis tous les canaux ou un seul.
- Depuis une piste, on choisit le point de prise : Pre FX, Post FX ou Post Mixer. Les chaînes d'un rack sont proposées aussi.
- Une piste MIDI peut écouter le MIDI d'une autre, pris après ses effets MIDI. Si l'instrument de cette autre piste est un plugin VST3, elle peut aussi écouter les notes que le plugin joue lui-même (`docs/decisions/0038-notes-d-un-plugin.md`).

## Sorties

- Main, une autre piste, une sortie externe, ou « Sends Only ».
- Vers une piste, on choisit son entrée d'enregistrement ou directement un instrument ou un side-chain.
- Les sorties principales d'un plugin restent sur sa piste. Ses sorties supplémentaires ne s'entendent que si une piste audio les prend comme entrée.

## Monitoring

| Mode | Effet |
|---|---|
| Auto (défaut MIDI) | On entend l'entrée si la piste est armée, sauf pendant qu'un de ses clips joue |
| In | On entend toujours l'entrée, les clips de la piste se taisent, l'activateur devient bleu |
| Off (défaut audio) | On n'entend jamais l'entrée |

## Mono et stéréo

Les chaînes sont toujours stéréo. Une entrée mono est dupliquée et enregistrée en mono. Une sortie mono reçoit la somme atténuée de 6 dB.

## Clavier MIDI d'ordinateur

`M` l'active. La rangée du milieu joue les touches blanches à partir de C3, celle du dessus les noires. Les touches `Z` et `X` en position QWERTY (`W` et `X` sur un clavier AZERTY) changent d'octave, `C` et `V` la vélocité par pas de 20. `Shift` rend aux lettres leur rôle de raccourci.

