# 0034 — Linux : le pilote PulseAudio de cpal quand JACK ne répond pas

Date : 22/12/2026. Constat : sans `pw-jack`, Ubuntu charge la `libjack` de JACK2, aucun serveur ne répond, et Nova retombait sur ALSA. ALSA ne connaît que les cartes : une enceinte Bluetooth n'y figure pas, et une carte y porte une douzaine de noms.

- Ordre par défaut : JACK, PulseAudio (servi par PipeWire), ALSA. L'option `pipewire` de cpal reste impossible sous 22.04 (0003).
- Une sortie porte le nom du bureau : prise active, puis carte (« Haut-parleur - HT-G700 »). Les « Monitor of… » ne sont pas listés.
- ALSA ne montre plus que `plughw` (convertit format et fréquence) et les ponts vers le serveur de son.
- Bloc de 512 par défaut : le réglage propre à PulseAudio peut atteindre deux secondes.
- `cpal` ne donne pas la priorité temps réel à ces threads : le premier callback dit qui il est, un autre thread demande la priorité à RTKit.
- Un périphérique enregistré mais absent au lancement : Nova prend celui par défaut et le dit.
- `cpal` ne transmet pas les coupures signalées par ce serveur : Nova compte les blocs calculés trop tard (plus de deux périodes). Une coupure due au serveur seul n'est pas comptée.
- Mesures : trois lancements par fréquence sur une boucle virtuelle PipeWire (conteneur), rien de perdu ; la prise arrive 17 à 19 ms trop tard à 48 kHz, 29 ms à 44,1 kHz. JACK reste donc le premier choix. Sortie Bluetooth : 155 ms de latence.
