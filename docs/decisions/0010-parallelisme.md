# 0010 — Threads de renfort du moteur

Date : 22/12/2026. Mesures : `nova-cli engine-bench`, blocs de 128 à 48 kHz, 8 threads matériels.

- Les nœuds d'un même niveau du graphe se partagent par un compteur atomique. Résultat identique au bit près à un seul thread (test avec 1, 3 et 7 renforts).
- 128 pistes warpées : 35 % de la période seul, 9 % avec les renforts (médianes). 64 pistes : 17 % contre 6 %.
- Sous 10 % de charge, le callback travaille seul : réveiller les renforts coûterait plus que le gain.
- Écart à la règle « aucun appel système » : le réveil d'un renfort endormi (`futex`), qui ne bloque pas. Des renforts en attente active prendraient sept cœurs en permanence.
- Un renfort qui n'obtient pas la priorité temps réel s'arrête : il ferait attendre le callback.
- Surcharge : Linux tue un processus dont un thread temps réel tourne trop longtemps sans dormir (constaté au banc). Nova demande les 200 ms que le système accorde, au lieu des 50 ms par défaut de `audio_thread_priority`, et rend du silence après 100 ms jusqu'à rattraper le retard. Vérifié à 600 et 1 500 pistes (442 % de charge sur un seul thread).
- Attente active bornée : avec deux Nova ouverts, un thread temps réel attendait un renfort privé de son cœur, jusqu'à 104 ms, et Linux tuait le processus (2 lancements sur 10). Après 1 ms d'attente, le thread dort par pas de 20 µs.
