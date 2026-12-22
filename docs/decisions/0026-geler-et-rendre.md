# 0026. Geler et rendre en audio

- Une piste gelée a un seul fichier, du premier clip à la fin de son dernier son ; Live en écrit un par clip. Chaque clip sait quelle partie il joue, en ticks du moment du gel : déplacé, coupé ou copié, il garde son son. Les clips et les devices restent dans le document : dégeler le rend tel qu'il était.
- Le rendu part du début du morceau, plug-ins compris, sans les pistes dont la piste gelée ne dépend pas. Ce qui sonne après un clip (jusqu'à 60 s, arrêt après 5 s sous −164 dBFS) devient un clip hachuré, retiré au dégel.
- Au tempo du gel, le fichier est joué tel quel. À un autre tempo, il est warpé en « Beats ». Mesures contre les pistes d'origine, réverbération et delay compris : −160 dB gelé et aplati, aussi avec une rampe de tempo. Un clip rendu à travers une rampe n'est pas warpé, pour rester exact.
- Une piste dont une autre prend le son avant ses effets, d'un device ou d'une chaîne, ou les notes, ne se gèle pas : ce signal disparaîtrait. Consolider et les fondus attendent aussi le dégel.
- Clips choisis : rendus avec leur queue. Temps choisi : exactement ce qu'on y entend. Dans les deux cas, la source est coupée au besoin et désactivée.
- « Bounce to New Track » d'un groupe est pris après son mixer ; la nouvelle piste ne garde que ses départs. « Flatten » est « Bounce Track in Place » sur une piste gelée, comme dans 12.4.
