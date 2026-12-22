# 0022 — Sampler et synthé

Date : 22/12/2026.

- **Première tranche sur C1 (36).** Le manuel dit seulement que les tranches se jouent chromatiquement. C1 est aussi le premier pad d'un Drum Rack : un clip découpé se rejoue de la même façon par les deux.
- **Lecture.** À C3 sans transposition, le fichier sort bit pour bit. Ailleurs, des noyaux de 24 points et plus, un jeu par huitième d'octave : alias sous −70 dB, coût borné. Le sinc à 48 points des clips coûtait trop cher pour des accords aigus.
- **Ondes.** Segments droits dont chaque coin est corrigé par une table (BLEP et BLAMP, 8 échantillons de part et d'autre) : alias sous −70 dB sous 20 kHz, −55 dB pour l'onde saturée.
- **Notes à l'échantillon.** Le bloc est coupé à chaque note. Un choix discret attend 3 ms de silence, sauf si rien ne sonne.
- **Boucle déplacée** pendant qu'elle sonne : fondu de 10 ms entre l'ancienne et la nouvelle. Balayage de tous les paramètres : résidu sous −50 dB.
- **Choix de Nova, faute de chiffres dans le manuel :** plages de modulation, valeurs par défaut, « Beat » compté depuis la note et « Sync » sur la grille du morceau, « Trigger » (enveloppe) qui joue au moins un cycle entier.
- **Mesures.** Sampler 1,6 % et synthé 3,3 % du temps réel sur la piste d'accords de `tests/realtime.rs`.
- **Absent :** le warp dans le sampler. Le format de fichier permet de l'ajouter.
