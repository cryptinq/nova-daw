# 0033 — Installeurs

`cargo xtask package` compile avec le profil `dist` (sans symboles : 39 Mo au lieu de 266), sans `vst2` et sans les chemins de la machine, réunit les licences des crates dans `THIRD-PARTY.txt`, puis appelle `cargo-packager` 0.11.8.

- **deb** : dépend de `libasound2t64 | libasound2`. Avec `libasound2` seul, Ubuntu 24.04 installe `liboss4-salsa-asound2` et Nova ne démarre pas (mesuré dans un conteneur vierge). Nom du paquet : `nova-daw`.
- **AppImage** : `cargo-packager` pose `AppRun` avec des droits que l'outil AppImage refuse. `xtask` les corrige et recommence.
- **Ancienneté** : la CI construit sous Ubuntu 22.04 (glibc 2.35), le plus ancien système visé.
- **Windows** : installeur NSIS pour l'utilisateur seul, moteur C inclus, association `.nova`.
- **macOS** : `disable-library-validation` pour les plugins, texte du micro, signature locale (« - ») sans certificat. Pas d'association `.nova` : le Finder passe les fichiers par un événement que Nova ne reçoit pas.
- **Prises** : WAV ou AIFF au choix, comme « File Type » dans Live.
