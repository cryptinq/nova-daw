# 0005 — Arrangement : clips audio, fondus, rendu des clips

Date : 22/12/2026.

- Fichiers entièrement décodés en RAM, rééchantillonnés à la fréquence du moteur au chargement (rubato FFT). Pas de lecture depuis le disque : l'option « RAM » de la Vue Clip est donc toujours vraie et n'est pas affichée.
- Clip non warpé : position et longueur en ticks, point d'entrée dans le fichier en trames (`offset`). Une coupe recalcule `offset` à partir de la carte de tempo : le rendu reste identique à l'échantillon près (test « 100 coupes »).
- Fondus de clip en ticks, courbe `x^(4^c)`, c ∈ [−1, 1]. « Create Fades on Clip Edges » (4 ms) est un réglage, pas une donnée du document.
- Clips et formes d'onde dessinés par le shader de 0002. `cargo run --release -p nova-ui --example zoom_bench` : 50 pistes × 60 clips, 2560 × 1440, zoom continu, GTX 1050 Ti : **p95 3,73 ms** (budget 6 ms). Repli CPU (adaptateur sans tampons de stockage) : p95 32,0 ms.
