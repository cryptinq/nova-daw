# 0008 — Warp en mode Re-Pitch

Date : 22/12/2026.

- Lecture par sinus cardinal fenêtré (Kaiser, 24 passages par zéro, table de 512 phases), élargi au-dessus de la vitesse 1. Erreur mesurée sous −100 dB à 10 kHz, repliement sous −80 dB à vitesse 2 (tests de `nova-dsp::sinc`).
- La position dans le fichier est précalculée sur le thread d'interface en segments de droite, à 0,05 trame près, rampes de tempo comprises. Le thread audio ne fait qu'interpoler.
- Un clip warpé pour la première fois prend le tempo du morceau à sa position : rien ne bouge tant que son BPM n'est pas corrigé. La détection du tempo vient en phase 8.
- Changer le BPM garde la même portion du fichier et change la longueur du clip en temps.
- Le mode est affiché comme un texte : un menu à un seul choix serait factice.
