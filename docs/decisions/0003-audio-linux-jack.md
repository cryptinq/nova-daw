# 0003 — Audio Linux : backend JACK de cpal via PipeWire, anneau à une période

Date : 22/12/2026. Prototype : `spikes/audio`. Zorin 17 (Ubuntu 22.04), PipeWire 0.3.48, carte intégrée, 128 échantillons à 48 kHz.

- L'option `pipewire` de `cpal` 0.18 exige libpipewire ≥ 0.3.53 et ne compile pas sous Ubuntu 22.04. Sous Linux, Nova passe par l'option `jack`, servie par la couche JACK de PipeWire (ou par un vrai serveur JACK). L'option `pipewire` reste possible là où la bibliothèque est assez récente (CI Ubuntu 24.04).
- Le backend JACK de `cpal` ignore le nom de client demandé (`cpal_client_<pid>`) et n'impose pas la taille de bloc : elle doit égaler le quantum du serveur (`PIPEWIRE_QUANTUM`, à poser par Nova avant de se connecter). À corriger en phase 1 (correctif local de `cpal`).
- Entrée et sortie démarrent à des cycles différents : l'anneau garde jusqu'à deux périodes de retard inutiles. La sortie retire l'excédent et garde une période de réserve. Sans réserve, PipeWire n'ordonnant pas l'entrée avant la sortie, l'anneau se vide à chaque cycle.
- Latence aller-retour estimée, sans câble : 2,7 ms d'entrée + 2,67 ms d'anneau + 2,6 ms de sortie ≈ 8 ms, convertisseurs non compris. Le trajet dans le graphe mesuré par impulsion vaut 0 période.
- Stabilité, mode boucle : 3 min au repos, 0 xrun ; 3 min avec 8 cœurs saturés, 1 xrun ; compilation complète, 4 xruns du graphe, callbacks de Nova jamais en retard. Pendant une première compilation lourde d'egui et wgpu, 7 callbacks ont pris jusqu'à 18,6 ms : piste probable, pression mémoire. À mesurer en phase 1 avec `mlockall`.
- Sous PipeWire 0.3.48, `PIPEWIRE_QUANTUM` n'est qu'une demande : avec un flux Firefox ouvert, la sortie est passée à 512 échantillons pendant que l'entrée restait à 128. Les deux flux de `cpal` sont deux nœuds qui peuvent dépendre de pilotes différents. Nova devra afficher la taille de bloc réelle de chaque sens et proposer d'imposer le quantum (`clock.force-quantum`).
- Threads audio en SCHED_RR 20 via RTKit. `assert_no_alloc` actif en debug : aucune allocation dans les callbacks.
