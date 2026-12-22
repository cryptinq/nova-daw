# 0024. Export

- L'export lit les nœuds du graphe pendant un rendu hors ligne ordinaire. Main est identique au bit près à ce que donne la lecture (`nova-io/tests/export.rs`) ; la somme des pistes rend Main à moins de −110 dB.
- « Include Return and Main Effects » rend chaque piste seule, en solo avec ses returns, à travers Main : un passage par piste.
- Les plugins de l'export sont des instances à part, créées avec l'état du moment. La lecture n'est pas touchée et le travail se fait dans un autre thread. Coût : la mémoire de ces plugins pendant l'export.
- Fréquence plus haute que celle du projet : rendu direct à cette fréquence. Plus basse : rendu à celle du projet, puis conversion, comme Live.
- Dither rectangulaire ou triangulaire. POW-r, sous licence, est absent. En 32 bits flottants, rien n'est coupé.
- FLAC 32 bits en entiers. Tout passe par des fichiers `.part`, renommés à la fin : annuler ne laisse rien et ne remplace rien.
