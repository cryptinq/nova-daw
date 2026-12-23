# 0036 — Fenêtre par X11 sous GNOME, dialogues hors du fil de l'interface

Constat (22 et 23/12/2026) : Nova disparaissait, `WL: error in client communication` dans le journal, code de sortie 1. `rfd` bloquait le fil de l'interface tant qu'un dialogue était ouvert. La souris remplit alors la file Wayland (16,7 Ko), et GNOME 43 coupe la connexion au premier réveil, donc à la réponse.

- `ask.rs` : les dialogues de fichiers sont attendus par un autre thread, les questions sont dessinées dans la fenêtre. La suite est une fonction qui reçoit la réponse.
- Sous GNOME, la fenêtre passe par X11 : GNOME n'encadre pas les fenêtres Wayland, et le cadre de `winit` n'est pas celui du système. Ailleurs, Wayland reste.
- Mesure, dans un GNOME 43 isolé, question ouverte et souris agitée 15 s : l'ancienne version meurt à la réponse, la nouvelle continue sous Wayland et X11. Processus gelé 30 s : Wayland le tue, X11 non.
- Coût : pas de zoom par pincement, et une image agrandie par GNOME si l'échelle de l'écran est fractionnaire.
- Une panique ou une erreur de fenêtre est écrite dans `crash.log`, à côté de `settings.json`.
- Nova ne demande pas de position : le bureau ouvre le splash sur l'écran actif (celui du pointeur sous GNOME), puis Nova se centre sur cet écran. Mesuré avec deux écrans, dans les deux sens.
