# 11. Navigateur, projets, export

## Navigateur

- Trois zones : collections de couleur et catégories (sons, percussions, instruments, effets audio, effets MIDI, plugins, clips, samples), lieux (bibliothèque, projet courant, dossiers ajoutés), résultats.
- `Ctrl/Cmd+F` va à la recherche en sélectionnant le texte présent. Filtres par étiquettes, combinables. Boutons précédent et suivant.
- Pré-écoute au clic, calée sur le tempo du projet, ou brute au choix. Volume propre.
- Glisser vers une piste, un espace vide, un pad ou un device. `Entrée` ou double-clic charge sur la piste sélectionnée.
- L'index est dans SQLite, tenu à jour par surveillance des dossiers. Rien ne bloque l'interface.

## Projets

```
Mon Morceau Project/
├── Mon Morceau.trame
├── Backup/
└── Samples/
    ├── Imported/
    ├── Recorded/
    └── Processed/   Consolidate, Crop, Freeze, Reverse, Bounce
```

- Avant la première sauvegarde, les fichiers vont dans un dossier temporaire.
- Un sample importé est référencé, pas copié. « Collect All and Save » copie tout dans le projet.
- Fichier manquant : signalé dans la barre d'état, clip muet, recherche automatique puis choix à la main.
- Modèles de projet et projet par défaut. Un clip ou une piste se glisse d'un projet vers un autre par le navigateur.

## Freeze et bounce

- **Freeze** : rend la piste avec ses devices et libère le CPU. On peut encore régler le mixer et déplacer, copier ou couper les clips, mais plus toucher aux devices. Réversible. **Flatten** remplace la piste par l'audio.
- **Bounce to New Track** (`Ctrl/Cmd+B`) rend la sélection sur une nouvelle piste audio. **Bounce in Place** remplace la piste.
- **Paste Bounced Audio** (`Ctrl+Alt+V`, `Cmd+Option+V`) colle le rendu de ce qui a été copié.
- Lis les chapitres `bounce-to-audio` et `computer-audio-resources-and-strategies`.

## Export

- `Ctrl/Cmd+Shift+R`\*. Source : Main, une piste, les pistes sélectionnées, ou chacune dans son fichier avec ou sans returns et effets de Main.
- Plage : la sélection, la boucle ou le morceau. « Render as Loop » fait deux tours et garde le second, pour que les queues de réverbération bouclent.
- WAV, AIFF ou FLAC en 16, 24 et 32 bits. Conversion de fréquence, normalisation, mono, dither. Pas de MP3 en première version.
- Hors ligne et plus vite que le temps réel, avec progression, annulation et mesure LUFS à la fin.
- Export d'un clip MIDI en `.mid`.

