# 0038 — Notes jouées par un plugin instrument

- Un instrument VST3 peut sortir du MIDI (arpégiateur, séquenceur). Nova le recevait mais ne le lisait jamais.
- Le manuel de Live (18.5.2.8) place l'écoute d'une piste « après les effets MIDI, juste avant l'instrument ». Il ne dit pas comment la sortie MIDI d'un plugin est proposée.
- **Choix** : l'écoute d'une piste ne change pas. Le menu d'entrée MIDI ajoute « piste · plugin » pour les pistes dont l'instrument est un VST3, même dans un rack.
- Plugin éteint : plus de nouvelle note, celles en cours se terminent. Plugin retiré ou source changée : les notes tenues sont relâchées.
- **Limites** : le VST2 n'est pas lu. Seuls les messages de canal passent, pas le SysEx. Si l'instrument attend un side-chain en retard, ses notes arrivent avec ce retard.
- Preuve : `the_notes_an_instrument_makes_reach_the_track_that_listens_to_it` (rendu hors ligne).
