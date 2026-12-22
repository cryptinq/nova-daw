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

## Phase 1 : moteur, transport, métronome

Lancement : `pw-jack cargo run --release -p nova-app` (sans `pw-jack`, Nova prend ALSA).

- [ ] **Métronome à l'oreille.** `O` active le clic, `Espace` lance. Le premier temps de chaque mesure est plus aigu. Passe la signature à 6/8 : le clic suit les croches et l'accent tombe toutes les six. Dans le menu du métronome, 1/1 doit être grisé en 3/4.
- [ ] **Transport.** Règle la position à 3.1.1, `Espace` lit depuis 3.1.1, `Espace` arrête, `Shift+Espace` reprend où la lecture s'était arrêtée, `Home` (ou double-clic sur Stop) ramène à 1.1.1.
- [ ] **Boucle.** Active la boucle, début 2.1.1, longueur 1.0.0 : la position revient de 3.1.1 à 2.1.1 sans clic parasite ni temps sauté.
- [ ] **Tempo.** Glisse le champ du tempo vers le haut avec et sans `Shift` (plus fin) ; tape une valeur puis `Entrée`, puis `Échap` sur une autre (pas de changement) ; double-clic ramène 120. Tap quatre fois en rythme : le tempo suit. `Ctrl+Z` annule un glissé entier en une seule fois.
- [ ] **Réglages audio (`Ctrl+,`).** Change de pilote (JACK, ALSA) puis de fréquence pendant la lecture : le son reprend, la position continue, la barre d'état affiche le nouveau périphérique et la taille de bloc réelle.
- [ ] **Vumètre et CPU.** Le vumètre de sortie bouge sur le clic ; la charge CPU reste à quelques pour cent.
- [ ] **Clavier AZERTY.** `O` déclenche bien le métronome, et rien ne se déclenche pendant la saisie dans un champ.
