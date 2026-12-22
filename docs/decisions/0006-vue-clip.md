# 0006 — Vue Clip d'un clip audio non warpé

Date : 22/12/2026.

- Le manuel (§ 9.2.1 et 9.3) ne dit pas ce que devient le bord du clip dans l'arrangement quand on change Start ou End. Choix : le bord bouge et le son reste à sa place dans le temps, comme en tirant le bord dans l'arrangement. Vérifié par le test `clip_view_start_and_end_trim_without_moving_the_audio`.
- « Crop Sample » et « Reverse » de la Vue Clip écrivent un nouveau fichier avec la partie jouée. L'original n'est jamais modifié.
- Gain de −70 dB (affiché « -inf », silence) à +24 dB. Le bas de l'échelle n'est pas donné par le manuel.
- `Ctrl+Alt+…` fonctionne aussi sous Windows : AltGr n'est ignoré que dans un champ de texte, comme le demande `spec/01`.
