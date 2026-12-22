# 0014. MIDI en direct et enregistrement

- **« Track In »** : le retard de la piste d'origine ne s'applique pas aux notes transmises. Les canaux sont réunis en un seul, sauf si le plugin est réglé sur MPE. L'expression MPE n'est pas écrite dans les clips.
- **Ports** : actifs en entrée par défaut, sauf « Midi Through », qui renvoie à Nova ce qu'elle émet. Sync et Remote par port sont absents.
- **Clips déjà présents** (le manuel ne le dit pas) : la prise les remplace sur sa plage. Avec l'overdub, elle s'y mélange.
- **En boucle, sans overdub** : la dernière passe reste. Les take lanes arrivent en phase 7.
- **Bords d'une prise** : un départ sur une ligne de grille y reste exactement. Sans cela, l'arrondi à l'échantillon posait le clip 80 ticks trop tard.
- **Capture MIDI** : un silence de 4 s sépare deux phrases. Seule la dernière est cadrée ; les précédentes restent dans le clip, avant son début.
- **Fichiers `.mid`** (le manuel ne parle que du marqueur d'insertion) : une piste par piste du fichier, vers le bas, comme pour l'audio, et des clips de mesures entières. Nova demande s'il faut prendre le tempo et les signatures, seulement s'ils diffèrent ; ils remplacent alors tout ce qui suit. L'export écrit ce que le clip joue, boucles déroulées, avec le tempo et les signatures dessous.
