# 9. Plugins

## Sources et scan

- VST3 : dossiers système, plus un dossier au choix. VST2 : dossier au choix, plus les dossiers système sous macOS et Linux. Les deux formats ne partagent pas un dossier.
- Linux : `~/.vst3`, `/usr/lib/vst3`, `/usr/local/lib/vst3`, et pour VST2 `~/.vst`, `/usr/lib/vst`, `/usr/local/lib/vst`.
- Scan au lancement, en arrière-plan, des fichiers nouveaux ou modifiés. Bouton « Rescan ». `Alt/Option+clic` efface la base et reprend tout.
- Maintenir `Alt/Option` au démarrage saute le scan.
- Un plugin fautif est listé avec la raison (plantage, délai dépassé, erreur) et un bouton pour réessayer.
- Le navigateur les classe par format, éditeur et catégorie, instruments et effets séparés.

## Dans la Vue Device

- Barre de titre : ouvrir la fenêtre, déplier les paramètres, Configure, presets.
- Pad X-Y avec un paramètre au choix par axe.
- Jusqu'à 64 paramètres : tous affichés en curseurs. Au-delà, le panneau est vide et se remplit avec Configure.
- **Configure** : ouvre la fenêtre du plugin, chaque paramètre touché s'ajoute au panneau. Glisser pour ordonner, `Suppr` pour retirer. Retirer un paramètre automatisé ou mappé demande confirmation.
- Un paramètre s'ajoute aussi quand on l'automatise ou qu'on le mappe. La liste est propre à l'instance.

## Fenêtres

- L'interface du plugin s'ouvre dans une fenêtre flottante, au-dessus de l'application, avec son échelle correcte sur écran HiDPI.
- Trois réglages : plusieurs fenêtres à la fois, masquer celles des pistes non sélectionnées, ouvrir automatiquement à l'ajout. `Ctrl/Cmd` à l'ouverture garde les autres ouvertes.
- `Ctrl+Alt+P` (`Cmd+Option+P`) montre ou cache toutes les fenêtres.
- Le plugin peut demander à changer de taille. La position est mémorisée.

## Paramètres et état

- Les valeurs circulent dans les deux sens entre fenêtre, panneau et automation.
- Un geste dans la fenêtre du plugin crée une seule étape d'historique.
- Presets VST3 en `.vstpreset`. Presets et banques VST2 en `.fxp` et `.fxb`.
- L'état complet est enregistré dans le projet. Un plugin absent laisse un device de remplacement qui garde état, paramètres et automation, et redevient actif quand le plugin revient.

## Audio et MIDI

- Le plugin reçoit tempo, signature, position, boucle et état de lecture.
- Side-chain : source, point de prise, gain, mélange, et mute de la source pour vérifier.
- Sorties multiples : chaque sortie supplémentaire se choisit comme entrée d'une piste audio.
- Plugin multitimbral : une piste MIDI par canal, envoyée vers la piste de l'instrument.
- MPE et expressions par note pour les plugins VST3 qui les acceptent.
- En export, le plugin passe en mode hors ligne.

