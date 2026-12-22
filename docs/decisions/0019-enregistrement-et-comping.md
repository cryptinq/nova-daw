# 0019 — Enregistrement et comping

Date : 22/12/2026.

- **Position** : `lecture − capture` de `cpal`, moyenné, plus la latence du graphe et « Driver Error Compensation ». Mesuré sur JACK `dummy` : décalage constant, égal aux latences déclarées.
- **Départ d'une prise** : le moteur envoie en continu ce que reçoivent les pistes armées ; le fichier garde les 3 dernières secondes en mémoire et commence donc au bon échantillon.
- **Fichiers** : en-tête réécrit quatre fois par seconde. Projet jamais enregistré : dossier de données de l'utilisateur, pas le cache.
- **Boucle** : un seul fichier par piste ; chaque passe est un clip sur sa take lane. La dernière passe est copiée dans la lane principale : interrompue, elle laisse voir la précédente après elle.
- **Tempo changé pendant une prise** : le clip est warpé avec un marqueur à chaque changement.
- **Fondu enchaîné** : à cheval sur le bord, les deux clips jouant au-delà du leur. Par défaut 2 ms de chaque côté. Sans matière dans un des fichiers, chacun garde son fondu. Le manuel ne dit pas où il se place.
- **`Ctrl+↑↓`** : s'arrête à la première et à la dernière prise. En-têtes de take lanes sélectionnés : les réordonne. Accolade de boucle sélectionnée : la double ou la divise.
- **Trous d'une lane écoutée** : silence.
