# 0025. Dossiers de projet

- Sauvegarder hors d'un dossier de projet crée « Nom Project/ », comme Live. Un dossier est un projet si son nom finit par « Project » ou s'il contient `Samples` ou `Backup`.
- Les fichiers du dossier sont écrits par leur place dans celui-ci, les autres par leur chemin complet. Le dossier se déplace donc sans rien perdre après « Collect All and Save ».
- Ce qui est enregistré ou rendu avant la première sauvegarde va dans les données de Nova, puis dans le projet à la sauvegarde. Le nouveau chemin est inscrit dans tous les états de l'historique (`History::amend`) : annuler ne pointe jamais vers un fichier disparu.
- `Backup/` garde les dix dernières versions remplacées. Le manuel n'en donne pas le nombre.
- La recherche automatique n'accepte qu'un fichier de même nom, fréquence, longueur et nombre de canaux ; s'il y en a plusieurs, l'utilisateur choisit.
- Modèles et projet par défaut : `Templates/` de la User Library.
