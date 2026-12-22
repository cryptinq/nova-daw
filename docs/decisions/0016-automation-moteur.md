# 0016 — Automation : unités, précision, moteur

Date : 22/12/2026.

- **Valeurs normalisées dans l'unité du bouton** (0 en bas, 1 en haut) : une droite à l'écran est un geste régulier du fader. Un segment courbe est une exponentielle : on peut le couper sans changer sa forme.
- **Mixer** : le plan calcule la valeur exacte tous les 32 échantillons, avec une droite entre les deux. Mesure hors ligne : écart maximal de 0,0027 dB avec la courbe théorique (rampe droite, courbe, tempo de 120 à 60, piste en retard de 777 échantillons). Critère : 0,01 dB.
- **VST3** : tous les points d'un bloc partent avec leur offset, sauts compris, à la position compensée du device. Un paramètre immobile n'envoie rien. `nova-cli plugins --offsets`, 204 effets : 140 (LSP) appliquent le changement dès le début du bloc, 26 (DPF) le lisent et l'appliquent au bloc suivant, 4 réagissent plus tard, 34 sont muets ou aléatoires. Aucun ne suit l'échantillon : c'est leur limite, au pire 10,7 ms (bloc interne de 512).
- **VST2** : le format n'a pas d'offset. Le plugin reçoit la valeur de la fin du bloc.
- **Tempo** : son enveloppe est la carte de tempo du morceau, vue entre les bornes choisies pour la lane.
