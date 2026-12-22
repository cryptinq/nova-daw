# 0007 — Navigation dans l'arrangement

Date : 22/12/2026.

- Quantification globale : 1 mesure par défaut, enregistrée dans le projet. Un saut (locator, scrub) attend la prochaine limite pendant la lecture, au plus tard la fin de la boucle. À l'arrêt, il est immédiat.
- Maintenir la zone de scrub répète une tranche de la longueur de la quantification. Avec « None », rien ne se répète. Sauts et tranches sont exacts à l'échantillon (test `jumps_and_scrub_slices_are_sample_accurate`).
- Couper ou coller du temps emporte les changements de signature. Ce qui suit la plage garde sa signature.
- La signature de la barre de contrôle est celle en vigueur à la position affichée. L'éditer change tout son segment.
- Follow défile par pages.
