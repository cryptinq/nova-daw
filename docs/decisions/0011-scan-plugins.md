# 0011 — Scan et banc des plugins

Date : 22/12/2026. Banc : `nova-cli plugins`, conteneur Ubuntu 24.04, 254 classes VST3 et VST2.

- Pas de binaire `nova-probe` : l'exécutable se relance lui-même pour examiner un fichier. Un seul fichier à livrer, aucune version à accorder. Scan complet : 0,8 s. Plantage, blocage et fichier invalide sont testés (`nova-plugins/tests/scan.rs`).
- `--smoke` : 242 classes passent, 12 échouent par elles-mêmes, dans n'importe quel hôte (table `KNOWN`, avec la cause) : samplers sans son choisi, `ZamEQ2` (0/0), `ProM` et `ZamAutoSat` VST3 (refusent leur propre état ; Nova les garde actifs).
- `--reload` : dix effets sauvés puis rouverts, écart −150,5 dBFS. Sont écartés, et nommés, ceux dont le son dépend d'autre chose que de leurs paramètres (hasard, filtres calculés pour 44,1 kHz jusqu'au premier réglage).
- `--editors` : Dragonfly Hall ouvert 100 fois pendant le traitement, 0 bloc en retard sur 1 746.
- Xlib termine le programme à la première requête refusée. Room Builder (LSP) fermait ainsi l'hôte à la fermeture de son éditeur : Nova installe un gestionnaire d'erreurs avant le premier éditeur.
- À l'enregistrement, l'état du plugin remplace la liste des paramètres bougés : la rejouer après l'état pourrait changer de programme et défaire le reste.
