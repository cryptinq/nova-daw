# 0015. Mémoire des compilations

- **Constat** : `systemd-oomd` a tué le terminal deux fois le 22/12/2026 (03:27 et 06:13), pour une pression mémoire de 69 % et 82 %. Les compilations partageaient son cgroup.
- **Mesure** : avec les informations de debug complètes, une édition de liens prenait jusqu'à 1,9 Go, et il peut y en avoir huit à la fois sur 16 Go.
- **Choix** : tables de lignes seulement en profil `dev`, rien pour les dépendances. Une édition de liens descend sous 0,5 Go ; tout recompiler laisse au moins 10,5 Go libres. Les traces d'erreur gardent fichiers et lignes. Pour un débogueur : `CARGO_PROFILE_DEV_DEBUG=full`.
- **Filet** : `tools/contained` isole la commande dans un cgroup plafonné à 8 Go sans swap. `cargo xtask` l'utilise.
