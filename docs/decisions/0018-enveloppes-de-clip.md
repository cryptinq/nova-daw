# 0018 — Enveloppes de clip

Date : 22/12/2026.

- **Modulation seulement**, comme le manuel le décrit pour l'arrangement. Gain, volume et sends : part du réglage, de 0 à 100 %, en facteur linéaire, jamais au-dessus.
- **Paramètres de device** : décalage de ±100 % de la course autour du réglage, centre neutre. Le manuel dit « relative to their current setting » sans donner d'échelle.
- **Pan** : `réglage + valeur × min(réglage, 1 − réglage)`. Bouton au bord : aucun effet, et l'onglet le dit.
- **MIDI** : contrôleurs 0 à 119, pitch bend, pression. Au début d'un clip, modulation, expression, pédales (64 à 67), bend et pression reviennent au neutre (réglage « MIDI Envelope Auto-Reset »).
- **Contrôleurs enregistrés** : courbe simplifiée ; les pédales et les sauts de plus de 10 % restent des marches. Capture MIDI ne les garde que dans un nouveau clip.
- **Édition** : le même code que les lanes d'automation, donc les mêmes gestes. Enveloppe déliée : les champs et l'accolade de boucle de l'éditeur de notes règlent sa propre région.
- **Transposition et décalage du sample** : avec la transposition des clips, en phase 8.
