# 0009 — Mixer, solo et compensation

Date : 22/12/2026. Ce que le manuel ne chiffre pas est choisi ici.

- Fader de −70 (silence) à +6 dB, send jusqu'à 0 dB, retard de piste ± 1 s. Panoramique à puissance constante, 0 dB au centre et +3 dB aux extrêmes.
- Le retard et le gain sont portés par les connexions. Chaque nœud s'aligne sur son entrée la plus tardive, side-chains compris. Un retard de piste négatif fait attendre les autres pistes.
- Solo : un signal s'entend si son chemin passe par une piste en solo. Un return en solo s'entend donc sans les pistes sèches qui l'alimentent. « Solo in Place » est coupé par défaut, comme dans le manuel.
- Send « Pre » : pris après les devices, avant volume, pan et activateur.
- Une piste non surveillée ne compte pas dans la détection de cycle : son entrée ne sert qu'à enregistrer.
- Écrêtage aux sorties physiques seulement, jamais entre les pistes.
- Mesures (`offline::tests`) : pistes opposées avec 480 échantillons de latence, directement, par un groupe et par un return, sous −120 dBFS. Side-chain sous −120 dBFS dans les deux sens.
