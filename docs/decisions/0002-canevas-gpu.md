# 0002 — Clips et formes d'onde dessinés par un shader, egui pour le reste

Date : 22/12/2026. Prototype : `spikes/canvas`. Mesuré sur Zorin 17 (Ubuntu 22.04), GTX 1050 Ti, Vulkan, release.

- Un seul rappel de dessin wgpu par canevas. Chaque clip visible devient une instance de 56 octets : corps arrondi, barre de titre et forme d'onde (crête et RMS) sont calculés par pixel dans `waveform.wgsl`. Les crêtes de chaque fichier sont envoyées une fois, en pyramide (16 échantillons au niveau 0, 12 niveaux), dans un tampon de stockage.
- egui dessine encore les lanes, les filets et les noms de clips (préfixe le plus long qui tient, pour garder le cache de mise en page chaud pendant le zoom).
- 2560 × 1440, 2 972 clips visibles, zoom continu : **p95 1,73 ms** CPU par image (p50 1,58, max 2,61). Budget : 6 ms.
- Comparaison : maillages egui recalculés à chaque image, 1,15 M sommets : p95 33,8 ms. Clips en rectangles arrondis egui + formes d'onde GPU : p95 6,49 ms, dont 3,3 ms de tessellation.
- Le coût ne dépend ni du zoom ni de la durée des fichiers. Reste à faire en phase 2 : niveau sous 16 échantillons (tracé des échantillons au zoom maximal) et crêtes calculées en arrière-plan depuis les vrais fichiers.
- Captures sans écran : `egui_kittest` + llvmpipe, échelles 1 et 2 vérifiées à l'œil.
