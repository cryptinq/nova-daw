# Essais à faire à la main

Chaque phase ajoute ici ce qui ne peut pas se vérifier automatiquement. Coche une case quand l'essai est fait et note ce que tu as entendu ou vu.

## Phase 0 : prototypes

- [ ] **Dix minutes de lecture à 128 échantillons sans coupure.** Ferme les onglets qui jouent du son (un flux Firefox ouvert fait passer la sortie à 512 échantillons), puis :
  ```sh
  cd spikes/audio
  PIPEWIRE_QUANTUM=128/48000 pw-jack cargo run --release -- thru --seconds 600 --tone --mute-input
  ```
  Une sinusoïde de 440 Hz à −18 dBFS doit sonner dix minutes sans clic. Le bilan final doit afficher `xruns 0`, `ring under 0` et `late callbacks 0`. Pour imposer le quantum si un autre logiciel le change : `pw-metadata -n settings 0 clock.force-quantum 128`, puis remets `0` après l'essai.
- [ ] **Zoom et défilement du canevas au trackpad.**
  ```sh
  cd spikes/canvas && cargo run --release -- app
  ```
  Pincer ou Ctrl+molette zoome autour du pointeur, deux doigts défilent. Rien ne doit saccader avec les 3 000 clips visibles.

## Phase 1 : moteur, transport, métronome

Lancement : `pw-jack cargo run --release -p nova-app` (sans `pw-jack`, Nova prend PulseAudio).

- [ ] **Métronome à l'oreille.** `O` active le clic, `Espace` lance. Le premier temps de chaque mesure est plus aigu. Passe la signature à 6/8 : le clic suit les croches et l'accent tombe toutes les six. Dans le menu du métronome, 1/1 doit être grisé en 3/4.
- [ ] **Transport.** Règle la position à 3.1.1, `Espace` lit depuis 3.1.1, `Espace` arrête, `Shift+Espace` reprend où la lecture s'était arrêtée, `Home` (ou double-clic sur Stop) ramène à 1.1.1.
- [ ] **Boucle.** Active la boucle, début 2.1.1, longueur 1.0.0 : la position revient de 3.1.1 à 2.1.1 sans clic parasite ni temps sauté.
- [ ] **Tempo.** Glisse le champ du tempo vers le haut avec et sans `Shift` (plus fin) ; tape une valeur puis `Entrée`, puis `Échap` sur une autre (pas de changement) ; double-clic ramène 120. Tap quatre fois en rythme : le tempo suit. `Ctrl+Z` annule un glissé entier en une seule fois.
- [ ] **Réglages audio (`Ctrl+,`).** Change de pilote (JACK, PulseAudio, ALSA) puis de fréquence pendant la lecture : le son reprend, la position continue, la barre d'état affiche le nouveau périphérique et la taille de bloc réelle.
- [ ] **Vumètre et CPU.** Le vumètre de sortie bouge sur le clic ; la charge CPU reste à quelques pour cent.
- [ ] **Clavier AZERTY.** `O` déclenche bien le métronome, et rien ne se déclenche pendant la saisie dans un champ.

## Phase 2 : arrangement et clips audio

Lancement : `pw-jack cargo run --release -p nova-app`, puis dépose quelques fichiers audio dans les pistes.

- [ ] **Édition à la souris.** Déplace un clip par sa barre de titre, copie-le avec `Ctrl`, redimensionne-le par un bord en tirant vite vers l'extérieur, fais glisser son contenu avec `Ctrl+Shift`. `Alt` suspend l'aimantation. Chaque geste s'annule en un seul `Ctrl+Z`.
- [ ] **Fondus à l'oreille.** Tire les poignées d'un clip, puis `Ctrl+Alt+F` sur une plage à cheval sur deux clips : aucun clic à la jonction.
- [ ] **Zoom et défilement au trackpad.** Pincer, défiler, `Ctrl+Alt+glisser`, `Z` puis `X`, `H`, `W`, vue d'ensemble : rien ne saccade.
- [ ] **Locators.** « Set » pendant la lecture en pose un. En cliquer un autre pendant la lecture : le saut attend la mesure suivante et ne claque pas. Essaie `Ctrl+6` à `Ctrl+0` pour changer la quantification.
- [ ] **Scrub.** Maintiens le clic dans la bande des locators : la tranche se répète. Relâche : la lecture continue.
- [ ] **Suivi.** `Alt+Shift+F`. La vue suit la lecture, s'arrête de suivre quand tu édites ou défiles, reprend après un stop.
- [ ] **Signatures.** Clic droit dans la règle, insère un changement au milieu d'une mesure : la mesure incomplète est hachurée. Essaie les deux commandes qui la suppriment ou la complètent. Vérifie que le métronome suit.
- [ ] **Re-Pitch à l'oreille.** Double-clic sur le titre d'un clip, « Warp », règle son BPM. Change le tempo du morceau pendant la lecture : la hauteur suit, sans clic ni souffle. `Shift+glisser` un bord étire le clip.
- [ ] **Vue Clip.** Inverser, rogner et remplacer un fichier. L'original sur le disque ne change pas.
- [ ] **Sauvegarde.** Enregistre, ferme, rouvre : même projet, même zoom, mêmes hauteurs de pistes.

## Phase 3 : mixer et routing

Lancement : `pw-jack cargo run --release -p nova-app`, avec quelques fichiers audio sur trois ou quatre pistes.

- [ ] **Mixer.** `Ctrl+Alt+M` l'ouvre. Bouge un fader, un pan et un send pendant la lecture : aucun clic ni palier. `Shift` rend le geste plus fin, le double-clic ramène la valeur par défaut, un seul `Ctrl+Z` annule un geste.
- [ ] **Sélection multiple.** Sélectionne trois pistes avec `Ctrl`, bouge un fader : les trois bougent du même écart.
- [ ] **Solo.** `S` sur une piste, puis `Ctrl+clic` sur le solo d'une autre. Clic droit sur Solo, « Solo in Place » : les returns restent audibles.
- [ ] **Groupes.** `Ctrl+G`, replie le groupe (le résumé des clips s'affiche), baisse son fader, puis `Ctrl+Shift+G`. Fais glisser un en-tête au milieu d'un groupe pour l'y mettre, puis au-dehors.
- [ ] **Returns.** `Ctrl+Alt+T` en crée un. Envoie une piste dedans, passe le return en « Pre », coupe la piste : le send s'entend toujours.
- [ ] **Vumètres.** Pousse une piste au-dessus de 0 dB : son vumètre ne passe pas au rouge, celui de Main oui. Un clic sur la crête chiffrée la remet à zéro.
- [ ] **Retard de piste.** Section « D » du mixer : +20 ms puis −20 ms sur une piste rythmique, le décalage s'entend dans les deux sens.

## Phase 4 : plugins

Lancement : `pw-jack cargo run --release -p nova-app` (VST3), ou avec `--features vst2` pour charger aussi les VST2.

- [ ] **Scan.** Au premier lancement, la barre d'état compte les fichiers. `Ctrl+,`, onglet « Plug-ins » : choisis un dossier, « Rescan », puis `Alt+clic` sur « Rescan ». Relance avec `Alt` maintenu : pas de scan.
- [ ] **Ajout.** Sélectionne une piste, `Ctrl+Alt+4`, « Add Plug-in », tape quelques lettres, `Entrée` : la fenêtre du plugin s'ouvre, le son change.
- [ ] **Fenêtre à l'écoute.** Pendant la lecture, ouvre et ferme la fenêtre une dizaine de fois, bouge des réglages : aucune coupure. `Ctrl+Z` annule un geste entier. `Espace` dans la fenêtre lance et arrête la lecture.
- [ ] **Plusieurs fenêtres.** Ouvre-en deux, `Ctrl+Alt+P` les cache puis les remontre. Sélectionne une autre piste : elles se cachent.
- [ ] **Configure.** Sur un plugin à plus de 64 paramètres, « Configure » puis bouge trois réglages dans sa fenêtre : ils s'ajoutent. Glisse pour ordonner, `Suppr` pour retirer.
- [ ] **Side-chain à l'oreille.** Compresseur avec entrée side-chain sur une basse, source : la grosse caisse. La basse s'efface à chaque coup. « Mute » coupe la source.
- [ ] **Déplacer.** Glisse un device dans la chaîne, puis sur l'en-tête d'une autre piste ; avec `Ctrl`, il est copié.
- [ ] **Presets et A/B.** Enregistre un `.vstpreset`, change des réglages, recharge-le. Compare avec A/B.
- [ ] **Projet.** Enregistre, ferme, rouvre : même son. Renomme le dossier du plugin et rouvre : le device reste, marqué absent.
- [ ] **macOS et Windows.** Ouvrir et fermer un éditeur 100 fois pendant la lecture ne coupe pas le son.

## Phase 5 : MIDI

Lancement : `pw-jack cargo run --release -p nova-app`. `Ctrl+Shift+T` crée une piste MIDI ; ajoutes-y un instrument VST3.

- [ ] **Clavier de l'ordinateur.** `M`, puis `A` à `K` : l'instrument de la piste armée joue. `Z` et `X` changent d'octave. Change de fenêtre avec une touche tenue : la note s'arrête.
- [ ] **Clavier MIDI.** Branche-le pendant que Nova tourne : il apparaît dans les réglages, onglet MIDI. Joue vite et tiens des accords : ni note bloquée, ni irrégularité.
- [ ] **Éditeur de notes.** Double-clic sur un clip, dessine, déplace, étire, règle les vélocités. L'icône de casque fait entendre les notes touchées.
- [ ] **Enregistrer à l'oreille.** Décompte d'une mesure, `F9`, joue sur le métronome : à la relecture, les notes tombent où tu les as entendues. À refaire à 128 et à 1 024 échantillons.
- [ ] **Overdub en boucle.** Boucle de deux mesures, bouton `+`, ajoute des notes à chaque passe. Avec « Record Quantization », un premier `Ctrl+Z` retire la quantification, un second la prise.
- [ ] **Pas à pas.** Piste armée, casque actif : tiens un accord et appuie sur `→`.
- [ ] **Capture MIDI.** Projet vide, à l'arrêt, joue quatre mesures régulières puis `Ctrl+Shift+C` : le tempo trouvé doit être le tien.
- [ ] **Fichiers `.mid`.** Dépose un fichier à plusieurs pistes. Clic droit sur un clip, « Export MIDI Clip… », et ouvre le résultat dans un autre logiciel.

## Phase 6 : automation

Lancement : `pw-jack cargo run --release -p nova-app`. `A` montre et cache l'automation.

- [ ] **Dessiner.** Double-clic pour ajouter un point, glisse un segment, `Alt` pour le courber, `B` pour dessiner. Les gestes doivent être ceux de Live.
- [ ] **À l'oreille.** Automatise le volume, le pan et le filtre d'un plugin en rampes lentes, puis rapides : ni escalier, ni clic.
- [ ] **Enregistrer.** « Automation Arm », `F9`, bouge un fader puis un réglage dans la fenêtre d'un plugin. Au relâchement, l'ancienne automation reprend. `Ctrl+Z` retire le geste.
- [ ] **Suspendre.** À la lecture, bouge un réglage automatisé : son point devient gris. « Re-Enable Automation » le rétablit.
- [ ] **Tempo.** Automatise Song Tempo sur Main : le métronome suit sans décrocher.
- [ ] **Enveloppes de clip.** Vue Clip, onglet « Envelopes ». Sur un clip audio, creuse le gain. Sur un clip MIDI, dessine la modulation, « Linked » puis une boucle plus courte que le clip : les deux boucles se décalent.
- [ ] **Molette de modulation.** Enregistre-la avec des notes : l'enveloppe se voit dans l'onglet et se rejoue à l'identique.

## Phase 7 : enregistrement et comping

Lancement : `pw-jack cargo run --release -p nova-app`. Réglages, onglet Audio : choisis l'entrée. `pw-jack cargo run --release -p nova-cli -- audio-loopback` mesure le décalage si tu relies une sortie à une entrée par un câble.

- [ ] **Câble de bouclage.** Lance `audio-loopback`. S'il annonce un décalage, reporte-le dans « Driver Error Compensation » (en ms) et enregistre le métronome : les clics se superposent.
- [ ] **Micro ou instrument.** Choisis « Ext. In 1 » sur une piste, arme-la, décompte d'une mesure, `F9`. À la relecture, la prise est en place. Refais-le en monitoring In.
- [ ] **Vumètres d'entrée.** Ouvre le menu d'entrée d'une piste : chaque canal montre son niveau, rouge s'il sature.
- [ ] **Resampling.** Choisis « Resampling », enregistre pendant que le morceau joue : la prise contient le mixage, la piste elle-même se tait.
- [ ] **Boucle.** Quatre passes, puis `Ctrl+Alt+U` : quatre prises. Sélectionne un passage, `Entrée`. Peins avec `B`. Glisse un bord coloré. `T` écoute une prise.
- [ ] **Jonctions.** Assemble une voix à partir de plusieurs prises : ni clic, ni creux aux raccords.
- [ ] **Longue prise.** Enregistre une heure sur huit pistes : aucun échantillon perdu annoncé.
- [ ] **Débrancher l'interface** pendant une prise : le son déjà reçu est gardé.

## Phase 8 : warp

Lancement : `pw-jack cargo run --release -p nova-app`. Sélectionne un clip audio, `Shift+Tab` ouvre la Vue Clip.

- [ ] **Import.** Dépose une boucle, puis un morceau entier : ils se calent sur le métronome. Si le tempo est double ou moitié, « ÷2 » ou « ×2 » le corrige.
- [ ] **Les six modes à l'oreille.** Une batterie en Beats, une voix en Tones, une nappe en Texture, un mix en Complex et Complex Pro. Change le tempo pendant la lecture : aucun clic.
- [ ] **Marqueurs.** Double-clic sur un transitoire, glisse le marqueur, `Shift+glisser` le son dessous. `Ctrl+I` sur une sélection. Les gestes doivent être ceux de Live.
- [ ] **Warp From Here.** Sur un morceau joué sans métronome, clic droit sur un premier temps : la suite se cale, ce qui précède ne bouge pas.
- [ ] **Quantifier.** `Ctrl+U` sur une batterie un peu irrégulière, puis l'onglet « Quantize » avec une quantité de 50 %.
- [ ] **Lead.** Mets un morceau en « Lead » : le tempo et le métronome le suivent. Clic droit sur le tempo, « Unfollow Tempo Automation ».
- [ ] **Modulation.** Onglet « Envelopes », « Transposition » puis « Sample Offset » sur une boucle en Beats.
- [ ] **Beaucoup de pistes Complex.** Lance la lecture au milieu d'un projet qui en a dix ou plus : note s'il y a une coupure au départ.

## Phase 9 : devices natifs et racks

Lancement : `pw-jack cargo run --release -p nova-app`. Sélectionne une piste, `Ctrl+Alt+4`, « Add Device ».

- [ ] **Effets à l'oreille.** Chacun des huit sur une boucle connue, réglages extrêmes compris. Tourne les réglages pendant la lecture : aucun clic.
- [ ] **EQ.** Glisse les poignées, molette pour la largeur, casque pour écouter une bande. Le spectre suit le son.
- [ ] **Compresseur.** Side-chain depuis une grosse caisse : la réduction affichée correspond à ce que tu entends.
- [ ] **Effets MIDI.** Arpégiateur puis gamme devant un instrument, joue au clavier : ni note bloquée, ni retard.
- [ ] **Sampler.** Dépose un son dans la vue des devices. Règle début, longueur, boucle et fondu à la souris. Passe en « Slicing » : joue les tranches à partir de C1, double-clic pour en ajouter une.
- [ ] **Synthé.** Fais une basse, une nappe et un lead. « Mono » avec Legato et Glide, « Unison », modulation par la molette.
- [ ] **Racks.** `Ctrl+G` sur deux devices, ajoute une chaîne, mappe un réglage sur une macro, enregistre une variation. `Ctrl+Shift+G` défait le rack.
- [ ] **Drum Rack.** Dépose plusieurs sons sur un pad vide : ils remplissent les suivants. Échange deux pads, puis réunis-les avec `Alt`. Mets les deux charlestons dans le même « Choke ». `D` passe du rack au pad.
- [ ] **Tranches.** Clic droit sur une boucle de batterie, « Slice to New MIDI Track… ». Coupe l'original : le résultat sonne pareil. Déplace des notes.

## Phase 10 : navigateur, projets, export

Lancement : `pw-jack cargo run --release -p nova-app`. Le navigateur est à gauche, `Ctrl+Alt+B` l'affiche ou le cache.

- [ ] **Dossier de samples.** « Add Folder… », choisis ton plus gros dossier. La fenêtre reste fluide pendant la lecture des fichiers. Ajoute et supprime un fichier depuis le système : la liste suit.
- [ ] **Recherche.** `Ctrl+F`, tape deux mots, puis l'entonnoir pour les étiquettes. `↓` va aux résultats, `Entrée` charge.
- [ ] **Pré-écoute.** Lance le morceau, clique des boucles : chacune part sur la mesure suivante et reste calée. « Raw » la joue tout de suite, à son tempo. Passe vite de l'une à l'autre : aucun clic. Clique dans la forme d'onde.
- [ ] **Glisser.** Un son vers une piste, sous la dernière piste, sur un pad, dans un sampler. Un effet vers une piste. Un clip d'un autre projet, déplié dans la liste.
- [ ] **Couleurs et étiquettes.** Touches `1` à `7` sur une sélection, `0` pour retirer. « Tag Editor » dans le menu à trois points.
- [ ] **Presets et Hot-Swap.** Clic droit sur le titre d'un device, « Save to User Library… ». `Q`, puis `↓` et `Entrée` pour essayer les autres sur place. Refais-le avec un plugin.
- [ ] **Save Default Clip.** Règle le warp et le gain d'un clip, enregistre ses réglages, dépose le même fichier ailleurs.
- [ ] **Export.** Exporte Main en WAV 24 bits, réimporte-le sur une piste, inverse sa phase avec « Utility » : silence. Vérifie la mesure LUFS avec un autre outil.
- [ ] **Projet.** Enregistre, « Collect All and Save », déplace le dossier, rouvre : rien ne manque. Renomme un sample utilisé : la barre d'état le signale, « Search Folder… » le retrouve.
- [ ] **Geler.** `Ctrl+Alt+Shift+F` sur une piste lourde : la charge baisse. Déplace et coupe ses clips. Dégèle. `Ctrl+B` sur une sélection.

## Phase 11 : finitions et distribution

Lancement : `pw-jack cargo run --release -p nova-app`. Installeurs : `cargo xtask package`, fichiers dans `target/package`.

- [ ] **Installer.** `sudo apt install ./target/package/nova_0.1.0_amd64.deb`. Nova est dans le menu des applications avec son icône. Double-clic sur un projet `.nova` : il s'ouvre. Puis lance l'AppImage d'un double-clic.
- [ ] **Son des paquets.** Avec le deb puis l'AppImage : choisis JACK ou ALSA dans les réglages, joue un morceau, ouvre un plugin.
- [ ] **CI et autres systèmes.** Pousse le dépôt, lance « Installers » dans l'onglet Actions, récupère le `.dmg` et le `.exe`. Installe-les sur un vrai Mac et un vrai Windows : son, plugin VST3 et sa fenêtre, enregistrement d'un micro (macOS doit demander l'accès).
- [ ] **Signature.** Pour un `.dmg` signé et notarisé, ajoute au dépôt les secrets `APPLE_SIGNING_IDENTITY`, `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_ID`, `APPLE_PASSWORD` et `APPLE_TEAM_ID`. Sans eux, macOS avertit à la première ouverture. Windows avertit aussi tant que l'installeur n'est pas signé.
- [ ] **Réglages.** Thème clair, taille de l'interface, animations : tout revient au lancement suivant. Travaille dix minutes en thème clair : note ce qui se lit mal.
- [ ] **Palette et raccourcis.** `Ctrl+Shift+P`, tape une action. Change un raccourci dans les réglages, vérifie-le, rétablis-le.
- [ ] **Prises en AIFF.** « File Type » AIFF, enregistre, relis le fichier dans un autre logiciel.
- [ ] **Mappage MIDI.** `Ctrl+M`, clique un fader, bouge un bouton du contrôleur. Essaie un encodeur relatif et chaque mode de reprise. Les voyants du contrôleur suivent si « Remote » est actif en sortie.
- [ ] **Mappage clavier.** `Ctrl+K`, clique un bouton, tape une lettre.
- [ ] **Horloge MIDI.** Envoie-la à une boîte à rythmes : elle reste calée cinq minutes. Puis « External Sync » : Nova suit la machine, départs et arrêts compris.
- [ ] **MIDI Tools.** Onglets « Transform » et « Generate » d'un clip MIDI. Chaque outil à l'oreille, avec et sans « Auto Apply ».
- [ ] **Grooves.** `Ctrl+Alt+6`, glisse une boucle audio sur le pool pour en extraire le groove, applique-le à un clip MIDI, règle « Timing » et la quantité globale. « Commit » ne change rien au son.
- [ ] **Pistes liées.** Sélectionne deux pistes, clic droit, « Link Tracks ». Déplace, coupe, compe et arme : les deux suivent.
- [ ] **Lecteur d'écran.** Active Orca : parcours la barre de contrôle, les en-têtes, les clips et les notes. Note ce qui est muet ou confus.
- [ ] **Longue séance.** Une heure de vrai travail sur un de tes morceaux, plugins ouverts.
- [ ] **Sortie Bluetooth.** `cargo run --release -p nova-app`, sans `pw-jack`. Réglages, Audio, pilote PulseAudio : la liste des sorties est celle du bureau (« Haut-parleur - HT-G700 »). Joue un morceau, change de sortie pendant la lecture, éteins l'enceinte.
- [ ] **Enregistrer avec PulseAudio.** Joue sur un clic : la prise peut arriver jusqu'à 30 ms trop tard (mesuré sur une boucle virtuelle). Corrige avec « Driver Error Compensation », ou enregistre avec `pw-jack`.

## Fenêtre, thèmes et démarrage

- Lancer Nova depuis le menu : le splash, puis la fenêtre avec la barre de titre du bureau. L'agrandir, la réduire, la mettre en plein écran.
- Avec deux écrans, lancer Nova depuis l'un puis depuis l'autre : le splash et la fenêtre s'ouvrent sur l'écran où est la souris.
- Modifier un morceau, `Ctrl+N`, bouger la souris 20 secondes sur la question, répondre : Nova reste ouvert. Pareil avec « Save As… » et « Add Folder… ».
- Double-cliquer sous les pistes : une piste MIDI. Double-cliquer sur elle : un clip.
- Réglages, « Display & Input » : « New Theme », changer des couleurs, fermer et rouvrir Nova. « Import Theme… » avec un `.ask`.
- Glisser un fichier audio depuis le gestionnaire de fichiers.
- Ouvrir la fenêtre d'un plugin.
- Une piste avec un plugin qui sort du MIDI (l'arpégiateur de Luma par exemple), une seconde piste MIDI avec un instrument. Entrée de la seconde : « piste · plugin », « Monitor » sur « In ». Elle joue l'arpège, et s'arrête avec lui.
