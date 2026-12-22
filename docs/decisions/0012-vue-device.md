# 0012 — Vue Device

Date : 22/12/2026. Référence : manuel Live 12, `working-with-instruments-and-effects` et `using-plug-ins`.

- Sans navigateur avant la phase 10, un bouton « Add Plug-in » en bout de chaîne ouvre une liste avec recherche.
- Un plugin qui ne dit pas quand un geste finit : 0,5 s sans nouvelle valeur le termine, et il fait une seule étape d'annulation.
- `vst3-host` remet les gestes de l'éditeur avec le bloc audio suivant. Sans périphérique ou device désactivé, ils n'arrivaient jamais et `Ctrl+Z` annulait l'ajout du device (vu dans l'application réelle). Sans bloc depuis 200 ms, l'interface les relève elle-même.
- Beaucoup de plugins écrivent six décimales : le panneau raccourcit les nombres seuls, jamais un texte avec son unité.
- Copier, dupliquer ou enregistrer écrit d'abord l'état complet du plugin dans le document.
