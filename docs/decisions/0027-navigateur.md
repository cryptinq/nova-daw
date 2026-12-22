# 0027 : navigateur

- L'index vit dans `nova-library` : SQLite pour garder, la mémoire pour chercher, un seul fil pour les deux. Mesure en release sur 50 000 fichiers réels : 2,1 s pour tout indexer, moins de 23 ms par frappe, affichage compris ; image la plus longue pendant l'indexation : 44 ms.
- Une recherche trouve aussi le contenu d'un dossier par le nom du dossier. Dans Live, le dossier lui-même est un résultat que l'on déplie.
- `Ctrl+F` cherche partout, comme dans Live ; écrire dans le champ depuis une catégorie cherche dans cette catégorie.
- Les étiquettes automatiques viennent des mots du nom de fichier, pas du son. Fichiers de 60 s au plus, comme dans Live. Une boucle ou un coup unique se devine aussi à la durée (1,5 s).
- La pré-écoute est un second petit moteur ajouté après Main : départ à l'échantillon près sur la mesure suivante, 5 ms de fondu à l'arrêt. Son volume est dans le navigateur, pas sur Main.
- Presets et clips enregistrés sont de petits projets (`.novapreset`, `.novaclip`) : fichiers liés et migrations sont ceux des projets. « Save Default Clip » écrit `<son>.novaclip` à côté du son, comme le `.asd` de Live.
- Un double-clic sur un projet l'ouvre ; glissé, ses pistes viennent dans le morceau, sans les returns.
- Remplacer un device par le même garde son automation : seuls ses réglages changent.
- Absents : pré-écoute des clips MIDI et des presets, `.fxp` dans la liste (ils ne disent pas leur plug-in de façon sûre).
