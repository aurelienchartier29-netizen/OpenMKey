# Journal des modifications

## 1.2.0 — 2026-11-25

### Fenêtre et bureau
- **Barre de titre dessinée par OpenMKey**, aux couleurs de l'application :
  - à gauche, l'icône, le nom de l'application et celui de la page ;
  - à droite, les boutons réduire, agrandir/restaurer et fermer, plats et sur toute la hauteur. Fermer
    va jusqu'au bord et devient rouge au survol ;
  - le déplacement et le redimensionnement sont confiés au compositeur (KWin, Mutter…) ;
  - un double-clic agrandit ou restaure la fenêtre, et l'icône suit l'état réel même après un
    raccourci de KDE ;
  - le réglage « Barre de titre de l'application » ramène celle du bureau.
- **Une seule instance, une seule entrée de menu** :
  - un second lancement réveille la fenêtre ouverte ;
  - si Gear Lever ou AppImageLauncher intègre déjà l'AppImage, OpenMKey n'ajoute pas sa propre entrée
    et retire celle qu'il avait créée ;
  - un seul fichier de démarrage automatique ;
  - même identifiant pour l'app_id Wayland, le fichier .desktop et StartupWMClass.
- **Thème de KDE suivi en direct** (accent, clair/sombre) par le portail XDG, ou par `kdeglobals` en
  repli. Thèmes de l'application quand l'option est désactivée : Clair, Sombre et AMOLED.
- **Interface en français et en anglais**, selon la langue du système ou le choix fait dans les
  Paramètres.
- **Défilement** à la molette et au pavé tactile, fluide, avec une barre de défilement qu'on peut
  saisir. Le clic gauche ne fait plus jamais défiler.

### Assistant
- Nouvelle étape « Appareils » : la liste de ce qui est détecté, puis « Tous vos périphériques sont-ils
  reconnus ? », avec des conseils concrets si ce n'est pas le cas.
- Le contenu de chaque étape défile, et les boutons Retour / Continuer restent en bas. Les textes
  passent à la ligne. Les étapes ont été vérifiées à 760 × 600, avec une mise à l'échelle de 100 %,
  125 % et 150 %, en français et en anglais.

### Matériel et cohabitation avec TuxRGB
- **L'éclairage est retiré d'OpenMKey** : plus de page ni de commande d'éclairage. TuxRGB (OpenRGB)
  s'en charge. OpenMKey ne garde que la couleur de la LED du capteur et celles des paliers DPI.
  - Sur les souris ATK/VXE, le pilote refuse d'écrire dans les champs d'éclairage, y compris la
    minuterie d'extinction des LED que l'outil du fabricant modifiait avec la veille.
  - Les profils enregistrés par une ancienne version restent lisibles, leurs réglages d'éclairage en
    moins.
- **Écritures sûres** :
  - valeurs vérifiées par rapport aux limites de l'appareil ;
  - seuls les champs modifiés sont envoyés ;
  - au plus 60 rapports par seconde ;
  - relecture après chaque écriture ;
  - « Annuler » dans la notification, et « Restaurer les valeurs d'origine ».
- Les périphériques ne sont ouverts que le temps d'une série de commandes, puis refermés.
- **Branchement à chaud** par les évènements udev (socket netlink) : un appareil branché reçoit
  aussitôt son profil, sans vérification périodique ni CPU au repos.
- Avertissement discret si Piper, Solaar, Polychromatic, OpenRazer ou un logiciel Windows du
  fabricant tourne. TuxRGB et OpenRGB ne déclenchent aucun avertissement.

### Sécurité
- L'interface refuse de s'exécuter en root.
- Les règles udev n'utilisent plus que `TAG+="uaccess"`, et l'option `MODE="0666"` a disparu.
  L'installation passe par un programme d'aide pkexec, sans shell, qui vérifie chaque ligne écrite.
- Mises à jour : uniquement depuis les releases GitHub d'OpenMKey, avec un fichier SHA-256 obligatoire.
- Nouveau document [SECURITE.md](SECURITE.md).

### Performances
- Rendu Vulkan quand il est disponible, sinon OpenGL, puis logiciel : OpenGL n'est plus initialisé
  pour rien.
- Fermée dans la zone de notification (ou lancée réduite à l'ouverture de session), OpenMKey continue
  sans aucun pilote graphique chargé : environ 36 Mo au lieu de 250 Mo. La fenêtre complète revient
  dès qu'on la rouvre. Quand la fenêtre est réduite, la mémoire libre est rendue au système.
- Les indicateurs de chargement ne s'animent que lorsqu'ils sont visibles. Il n'y a plus de
  rafraîchissement toutes les 3 secondes. Au repos, la fenêtre ouverte n'utilise plus de CPU, contre
  une animation permanente en 1.1.

### Corrections
- Après un déplacement ou un redimensionnement géré par le gestionnaire de fenêtres, le clic suivant
  est bien traité.
- `openmkey --list | head` ne plante plus sur un tube fermé.

## 1.1.0 — 2026-11-25

### Nouveautés
- **Assistant de premier lancement** en 5 étapes :
  1. bienvenue ;
  2. installation des règles udev (pkexec), avec les options « sans logind » et « uinput » ;
  3. détection de ratbagd et d'OpenRazer, avec la commande d'installation adaptée à la distribution ;
  4. préférences ;
  5. détection des périphériques.

  L'assistant se relance depuis les Paramètres ou avec `--setup`.
- **Mises à jour depuis GitHub** : vérification au démarrage puis toutes les 12 h. Pour l'AppImage, la nouvelle version est téléchargée, contrôlée (taille, SHA-256 publié, signature AppImage) puis remplace l'ancienne ; un redémarrage suffit. L'installation peut aussi être automatique. En ligne de commande : `--check-update`.
- **Démarrage et arrière-plan** :
  - lancement à l'ouverture de session (fichier autostart XDG), éventuellement réduit ;
  - option « rester actif en arrière-plan » avec icône dans la barre système (StatusNotifierItem), qui affiche la batterie, le profil actif et la mise à jour disponible ;
  - fermeture propre à l'extinction.
- **Instance unique** : relancer OpenMKey ramène la fenêtre déjà ouverte.
- **Intégration au menu des applications** en un clic (entrée `.desktop` et icône).
- **Animations réduites** : option d'accessibilité qui coupe transitions et rebonds.

### Interface
- Mise en page adaptative :
  - rail de navigation repliable (automatiquement sous 1180 px, ou à la main) avec un indicateur de sélection qui glisse ;
  - pages sur une colonne sous 960 px ;
  - puces, nuanciers et badges qui passent à la ligne (FlexboxLayout) ;
  - paliers DPI qui rétrécissent quand ils sont nombreux ;
  - fenêtre utilisable dès 760 × 600.
- Animations Material 3 Expressive :
  - transitions de page et de périphérique (glissement et fondu) ;
  - cartes qui apparaissent l'une après l'autre ;
  - ressorts au clic sur les boutons, puces, touches et pastilles ;
  - indicateur de chargement à formes changeantes ;
  - notification qui glisse depuis le bas.
- Sliders expressifs :
  - piste épaisse avec icône intégrée ;
  - poignée animée par ressort, qui s'affine quand on la saisit ;
  - bulle de valeur qui apparaît en rebondissant ;
  - repères de crans ;
  - valeur affichée qui grossit pendant le glissement.

### Corrections
- Débordements horizontaux sur les petites fenêtres (éditeur de macros, paramètres, éclairage, console).
- Libellés des touches qui passaient à la ligne dans la vue clavier.

## 0.1.0 — 2026-11-25
Première version : pilotes ATK/VXE/VGN/Pulsar, Logitech HID++ 2.0, Razer, QMK VIA/Vial, passerelles ratbagd et OpenRazer, console HID, macros, profils par application, AppImage glibc ≥ 2.17.
