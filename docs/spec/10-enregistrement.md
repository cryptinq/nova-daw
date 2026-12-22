# 10. Enregistrement et comping

## 1. Déclencher

- Le bouton d'enregistrement écrit sur toutes les pistes armées, en créant de nouveaux clips.
- L'option « Start Playback with Record » lance aussi la lecture. `Shift` inverse ce choix.
- `F9` enregistre, `Shift+F9` arme l'enregistrement sans démarrer.
- Le décompte, le punch et la boucle s'appliquent (voir `02-transport.md`).

## 2. Audio

- Fichiers WAV dans `Samples/Recorded`. Format et résolution réglables, 24 bits par défaut\*.
- La position tient compte de la latence d'entrée, de sortie et de la compensation manuelle.
- « Keep Monitoring Latency » est actif par défaut en monitoring In et Auto : l'enregistrement garde le décalage entendu par le musicien. À couper pour un instrument acoustique ou un monitoring externe.
- L'en-tête WAV est mis à jour régulièrement, pour qu'un fichier interrompu reste lisible.

## 3. MIDI

- « MIDI Arrangement Overdub » mélange les notes jouées à celles du clip.
- Quantification à l'enregistrement, réglée dans le menu Edit. C'est une étape d'historique séparée : on peut l'annuler sans perdre la prise.
- Enregistrement pas à pas : piste armée et pré-écoute active, `→` avance d'un pas de grille et pose les notes tenues, `←` avec les notes tenues les efface.
- **Capture MIDI** : récupère ce qui vient d'être joué sur une piste armée ou écoutée. À l'arrêt, dans un projet sans clip et sans automation de tempo, il déduit le tempo entre 80 et 160 BPM et cale la boucle. Sinon, il garde le tempo existant.

## 4. En boucle

Chaque passe est conservée. Le clip montre la dernière, et chaque passe va dans sa propre take lane.

## 5. Comping

Confirme cette section dans le chapitre `comping`, écrite de mémoire :

- `Ctrl+Alt+U` (`Cmd+Option+U`) montre les take lanes de la piste. `Shift+Alt+T` (`Shift+Option+T`) en ajoute une. On peut aussi y déposer des clips.
- `T` écoute une take lane à la place de la piste. Une seule à la fois.
- Sélectionner une plage dans une prise puis `Entrée`, ou la peindre en mode Dessin, la copie dans la lane principale.
- `Ctrl/Cmd+↑` `↓` remplace la sélection de la lane principale par la prise voisine.
- Un surlignage montre d'où vient chaque morceau. Des fondus courts sont posés aux jonctions.
- Les prises se renomment, se dupliquent, se réordonnent et se suppriment. Elles existent pour l'audio et le MIDI.

