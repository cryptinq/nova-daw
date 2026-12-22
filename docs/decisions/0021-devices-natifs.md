# 0021 — Devices natifs

Date : 22/12/2026.

- **Paramètres.** Une table par device (nom, échelle, unité, défaut) dans `nova-core`, valeurs normalisées de 0 à 1. La carte, l'automation, les macros et le moteur lisent la même table.
- **Hors automation.** Le lookahead, l'oversampling et l'écoute d'une bande changent la latence ou n'ont de sens qu'à la main : `Spec.fixed` les retire des enveloppes et des macros.
- **Pas de clic.** Un contrôle continu glisse en deux temps de 3 ms ; un choix discret se fait sous un creux de 3 ms. Balayage de bout en bout de chaque paramètre : résidu sous −50 dB du crête (seuil du test).
- **Size de la réverbération.** « Fast » et « Slow » fondent d'une longueur à l'autre au lieu de glisser : un glissement laissait −40 dB de résidu.
- **Choix de Nova, le manuel ne donnant pas de chiffres :** courbe du makeup, forme Lin/Log de l'enveloppe, plages de l'ellipse de stéréo, durées de fondu.
- **Mesures.** EQ à 0,0004 dB de la théorie, compresseur à 0,03 dB de sa courbe, RT60 à 3 % près, aucun échantillon du limiteur au-dessus du plafond.
- **Garde temps réel.** `assert_no_alloc` n'agissait pas : aucun programme n'installait son allocateur. `nova-io` l'installe en debug, et `tests/realtime.rs` rend chaque device automatisé sous cette garde. Elle a trouvé une allocation à chaque conversion de `TempoMap`, corrigée.
- **Effets MIDI.** Le manuel se contredit pour Random en mode Alt : « Choices 2, Interval 2 » alterne C3 et D3, « Choices 12 » monterait jusqu'à C4. Le premier exemple, complet, fait foi : `Choices` notes, l'originale comprise. L'arpégiateur synchronisé suit la grille du morceau ; arrêté ou libre, il part à la première note. Le hasard est le même à chaque rendu. Groove absent jusqu'à la phase 11.
- **« Use Current Scale »** : gamme du clip sous la tête de lecture, sinon celle du set. Un accord réparti (strum) finit comme il a commencé, chaque note garde sa durée.
