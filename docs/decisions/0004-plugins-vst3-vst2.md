# 0004 — Plugins : `vst3-host` 0.12 et copie corrigée de `vst` 0.4

Date : 22/12/2026. Prototype : `spikes/plugins`. Conteneur Ubuntu 24.04 (`spikes/plugins/docker`), binaires compilés sous Ubuntu 22.04.

- Scan VST3 sûr, un processus `vst3-host-probe` par bundle : 37 bundles en 1,48 s, 0 écarté.
- Banc VST3, un processus par classe (43 classes, dont 7 de LSP) : chargement, activation de tous les bus, 1 s de traitement, vérification des NaN, sauvegarde puis restauration dans une instance neuve. **41/43 passent les contrôles de l'hôte** (critère : 41). Échecs connus : `ZamAutoSat` (synchronisation initiale du contrôleur), `ProM` (refuse son propre état).
- `ZamEQ2` (VST3 et VST2) sort des NaN à ses réglages par défaut, quel que soit l'hôte : son filtre en cloche divise 0 par 0 à 0 dB (`F = |G² − GB²| = 0`, source zam-plugins 4.2). Décision : Nova vérifie la sortie de chaque plugin, coupe celui qui produit un NaN et le signale.
- Éditeur Dragonfly Hall sous XWayland pendant le traitement : 20 ouvertures et fermetures, 0 verrou manqué, pire bloc 0,97 ms pour 10,67 ms de budget.
- VST2 : `vendor/vst`, copie de `vst` 0.4.0 avec les cinq corrections d'`architecture.md`. Les bibliothèques Linux n'exportent que `main` : la correction 1 les rend chargeables. **39/39 passent les contrôles de l'hôte.** Les instruments n'ont pas reçu de note dans ce banc (à faire en phase 4).
- La CI exécute ces bancs sous Ubuntu 24.04 avec les seuils 41 et 39.
