# 0029 — Horloge MIDI

- `docs/spec/` n'en parle pas, mais le manuel de Live oui (Synchronizing via MIDI). Nova envoie et suit l'horloge MIDI. Le timecode (MTC) n'est pas fait : absent de l'interface, listé dans `docs/plan.md`.
- Envoi : le moteur date chaque battement à l'échantillon, latence du graphe et de la carte comprises. Rien n'est envoyé à l'arrêt, sauf « Stop ». Position et « Continue » partent sur la double croche suivante ; en mode Pattern, « Start » part sur la mesure suivante.
- Réception : une droite passe par les 48 derniers battements. Avec 1 ms de gigue, le tempo est juste à 0,1 BPM et la position à 1 ms.
- La chanson rattrape son retard en jouant jusqu'à 8 % plus vite ou plus lentement ; au-delà de 150 ms, elle saute. Test : moins de 2 ms d'écart après 6 s.
- Le tempo suivi n'est pas une modification du document : rien à annuler ni à enregistrer. L'automation du tempo et les clips en Lead sont ignorés pendant ce temps.
- Une seule horloge à la fois : un autre port est écouté après une seconde de silence du premier.
