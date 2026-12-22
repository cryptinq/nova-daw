# Essais à faire à la main

Chaque phase ajoute ici ce qui ne peut pas se vérifier automatiquement. Coche une case quand l'essai est fait et note ce que tu as entendu ou vu.

## Phase 0 : prototypes

- [ ] **Dix minutes de lecture à 128 échantillons sans coupure.** Ferme les onglets qui jouent du son (un flux Firefox ouvert fait passer la sortie à 512 échantillons), puis :
  ```sh
  cd spikes/audio
  PIPEWIRE_QUANTUM=128/48000 pw-jack cargo run --release -- thru --seconds 600 --tone --mute-input
  ```
  Une sinusoïde de 440 Hz à −18 dBFS doit sonner dix minutes sans clic. Le bilan final doit afficher `xruns 0`, `ring under 0` et `late callbacks 0`. Pour imposer le quantum si un autre logiciel le change : `pw-metadata -n settings 0 clock.force-quantum 128`, puis remets `0` après l'essai.
- [ ] **Zoom et défilement du canevas au trackpad.**
  ```sh
  cd spikes/canvas && cargo run --release -- app
  ```
  Pincer ou Ctrl+molette zoome autour du pointeur, deux doigts défilent. Rien ne doit saccader avec les 3 000 clips visibles.
