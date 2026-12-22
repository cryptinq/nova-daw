# 0028 — Mappage MIDI et clavier

- Les liens sont dans le document (`Project.remote`), donc enregistrés avec le morceau et annulables. Le Takeover et le bouton Remote de chaque port sont des réglages de l'application.
- Un contrôle suit au plus un message MIDI et une touche. Un message peut mener plusieurs contrôles.
- Le type d'un encodeur relatif est deviné quand il répète trois fois la valeur d'un cran vers la gauche (127, 65, 63 ou 1) pendant le mappage. Il se change ensuite dans la liste. Les variantes « linéaires » ne sont pas proposées à part : un cran vaut toujours 1/127 de la plage.
- Un message mappé n'atteint plus les pistes, notes comprises (manuel).
- Rien ne dit quand la main quitte un contrôleur : les mouvements séparés de moins de 0,5 s font une seule annulation, et l'enregistrement d'automation tient la valeur jusqu'à l'arrêt (latch).
- Ctrl+C, X et V arrivaient d'egui sous forme d'événements « Copy, Cut, Paste » : ils n'atteignaient jamais les clips dans la vraie fenêtre. `clipboard_shortcuts` est coupé et `keymap::clipboard` fait le travail (vérifié sous Xvfb).
