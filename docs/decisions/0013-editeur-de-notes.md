# 0013. Éditeur de notes

- **Glisser dans le fond** : le manuel parle d'une plage de temps et des notes « entourées ». Nova retient les notes entièrement dans la plage *et* sur les touches parcourues.
- **Longueur et vélocité d'une note ajoutée** (non dites) : un pas de grille, vélocité 100. **Clip créé par double-clic** : une mesure, arrêtée au clip suivant.
- **Aimantation au déplacement** : libre sur le premier quart de pas, puis ligne de grille ou nombre entier de pas (le décalage d'origine est gardé), au plus proche.
- **`Ctrl+↑` `↓`** : le manuel l'associe à la note voisine et à la vélocité ±10. Nova garde la note voisine ; la vélocité se règle avec `Alt+glisser` ou dans sa lane.
- **Plusieurs clips** : l'axe du temps devient celui du morceau. Chaque clip montre sa boucle une fois, à sa place.
- **`X`** montre tout le clip, comme le dit la spec, au lieu de revenir au zoom précédent.
- **Mesure** (`zoom_bench -- --notes`, 10 000 notes, 2560 × 1440) : p95 4,7 ms sans l'édition, 7,0 ms quand toutes les notes sont transposées à chaque image. Les noms des clips sans rectangle de découpe propre ont ramené le zoom de l'arrangement de 5,30 à 4,06 ms.
