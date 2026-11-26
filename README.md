<p align="center">
  <img src="assets/openmkey.svg" width="120" alt="OpenMKey">
</p>

<h1 align="center">OpenMKey</h1>

<p align="center">
  <b>Configurez vos souris et claviers gaming sous Linux.</b><br>
  DPI · polling 8 kHz · LOD · Motion Sync · boutons · macros — Rust + Slint, Material 3 Expressive, AppImage<br>
  Français et anglais · l'éclairage RGB reste à TuxRGB / OpenRGB
</p>

<p align="center">
  <a href="https://github.com/aurelienchartier29-netizen/OpenMKey/releases/latest"><img src="https://img.shields.io/github/v/release/aurelienchartier29-netizen/OpenMKey?label=version&color=6d4aff" alt="Version"></a>
  <a href="https://github.com/aurelienchartier29-netizen/OpenMKey/releases"><img src="https://img.shields.io/github/downloads/aurelienchartier29-netizen/OpenMKey/total?label=t%C3%A9l%C3%A9chargements&color=2e7d32" alt="Téléchargements"></a>
  <img src="https://img.shields.io/badge/Linux-X11%20%7C%20Wayland-1e88e5?logo=linux&logoColor=white" alt="Linux">
  <img src="https://img.shields.io/badge/glibc-%E2%89%A5%202.17-455a64" alt="glibc ≥ 2.17">
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-GPL--3.0--or--later-e53935" alt="GPL-3.0-or-later"></a>
</p>

<p align="center">
  <a href="https://github.com/aurelienchartier29-netizen/OpenMKey/releases/latest"><b>Télécharger</b></a> ·
  <a href="#installation">Installation</a> ·
  <a href="#prise-en-charge">Prise en charge</a> ·
  <a href="CHANGELOG.md">Nouveautés</a> ·
  <a href="SECURITE.md">Sécurité</a>
</p>

![OpenMKey](docs/screenshots/03-souris.png)

## Installation

1. Téléchargez `OpenMKey-<version>-x86_64.AppImage` depuis les
   [releases](https://github.com/aurelienchartier29-netizen/OpenMKey/releases/latest).
2. Rendez le fichier exécutable et lancez-le :
   ```sh
   chmod +x OpenMKey-*-x86_64.AppImage
   ./OpenMKey-*-x86_64.AppImage
   ```
3. Au premier lancement, l'**assistant de configuration** vous guide :

   - il installe les règles udev, en vous demandant le mot de passe administrateur une seule fois ;
   - il liste les appareils détectés et donne des conseils si l'un d'eux manque ;
   - il détecte ratbagd et OpenRazer et donne la commande d'installation adaptée à votre distribution ;
   - il règle vos préférences : thème (celui de KDE par défaut), langue, lancement à l'ouverture de
     session, zone de notification, mises à jour.

Avec Gear Lever ou AppImageLauncher, intégrez l'AppImage comme d'habitude : OpenMKey le détecte et
n'ajoute pas de deuxième entrée dans le menu.

Une seule AppImage fonctionne sur toutes les distributions x86_64 avec glibc ≥ 2.17 (Ubuntu 18.04+,
Debian 10+, Fedora, Arch, openSUSE, Mint, Pop!_OS…), sous X11 comme sous Wayland. Sans FUSE, lancez-la
avec `--appimage-extract-and-run`. Le rendu utilise Vulkan quand le système en dispose, sinon OpenGL ;
`--software` force le rendu logiciel.

<p align="center">
  <img src="docs/screenshots/01-assistant.png" width="49%" alt="Assistant">
  <img src="docs/screenshots/02-assistant-appareils.png" width="49%" alt="Étape Appareils de l'assistant">
</p>

## Prise en charge

| Famille | Méthode | Réglages |
|---|---|---|
| **ATK · VXE · VGN · Pulsar · Kysona** (nRF52840) | Natif, protocole issu de la rétro-ingénierie communautaire | Paliers DPI X/Y + couleur des paliers (8), 125 Hz → 8 kHz, LOD 1/2 mm, Motion Sync, Ripple Control, Angle Snapping, mode capteur, debounce 0–30 ms, veille, boutons, profils embarqués, batterie |
| **Logitech** (HID++ 2.0) | Natif, spécification publique | DPI, polling jusqu'à 8 kHz, batterie, nom, firmware |
| **Razer** | Natif (protocole documenté par OpenRazer) ou démon OpenRazer | Paliers DPI X/Y, HyperPolling 8 kHz, veille, batterie |
| **QMK · VIA · Vial · Keychron** | Natif (protocole ouvert) | Remappage par couches avec rendu de la disposition, macros embarquées |
| **libratbag** (SteelSeries, Glorious, Roccat, ASUS, Logitech…) | Passerelle D-Bus `ratbagd` | Paliers DPI, polling, boutons, debounce, angle snapping, profils embarqués |
| Autres (Lamzu, Endgame Gear…) | Lecture seule | Identification, descripteur de rapports (console HID en mode développeur) |

Chaque protocole natif suit sa spécification ou sa référence publique. Ses sommes de contrôle et
encodages sont vérifiés par des tests contre des trames réelles capturées. Ils n'ont pas tous pu être
essayés sur chaque modèle physique : vos retours (sortie de `--list`) sont précieux.

<p align="center">
  <img src="docs/screenshots/04-clavier.png" width="49%" alt="Clavier">
  <img src="docs/screenshots/05-theme-clair.png" width="49%" alt="Thème clair">
</p>

## Fonctions

**Matériel**

- Paliers DPI (axes X/Y indépendants, couleur par palier), polling 125 Hz → 8 kHz, LOD, Motion Sync,
  Ripple Control, Angle Snapping, mode performance, debounce, veille, économie d'énergie, batterie.
- Remappage des boutons, profils embarqués, couleur de la LED du capteur.
- Chaque réglage est vérifié (limites de l'appareil), relu après écriture et peut être annulé ;
  « Restaurer les valeurs d'origine » remet l'appareil comme à l'ouverture.
- Claviers : disposition interactive, couches, macros embarquées, Rapid Trigger et point
  d'actionnement quand le firmware les expose.

**Logiciel**

- Profils logiciels appliqués automatiquement selon l'application au premier plan (X11, Hyprland, Sway)
  ou les processus lancés (GNOME et KDE sous Wayland), et dès qu'un appareil est branché.
- Branchement à chaud par les évènements udev : aucune vérification périodique, aucun CPU au repos.
- Éditeur de macros : touches, clics, délais, boucles, enregistrement au clavier, test via `uinput`.
- Console HID pour étudier de nouveaux protocoles (mode développeur).

**Éclairage : le rôle de TuxRGB**

OpenMKey ne gère pas l'éclairage RGB (effets, couleurs du corps, du logo, des zones, luminosité) :
c'est le travail de TuxRGB, basé sur OpenRGB. Les deux applications peuvent tourner en même temps.
OpenMKey ne règle que la LED du capteur, sous la souris, et les couleurs des paliers DPI. Il n'envoie
jamais de paquet qui modifierait l'éclairage par effet de bord. Voir [SECURITE.md](SECURITE.md).

**Application**

- Mises à jour depuis les releases GitHub : vérification automatique, puis téléchargement contrôlé par
  SHA-256 et remplacement de l'AppImage ; installation automatique possible.
- Lancement à l'ouverture de session et démarrage réduit ; icône dans la zone de notification, OpenMKey
  restant actif jusqu'à l'extinction. Fenêtre cachée = mémoire libérée.
- Barre de titre dessinée par l'application (désactivable), une seule instance, une seule entrée de
  menu (compatible Gear Lever et AppImageLauncher).
- Thème de KDE suivi en direct (accent, clair/sombre), ou thèmes Clair, Sombre et AMOLED.
- Interface en français et en anglais, selon la langue du système ou le choix fait dans les Paramètres.
- Interface adaptative : rail de navigation repliable, une ou deux colonnes selon la largeur.

<p align="center">
  <img src="docs/screenshots/06-rail-compact.png" width="42%" alt="Rail compact">
  <img src="docs/screenshots/07-parametres.png" width="56%" alt="Paramètres">
</p>

## Ligne de commande

```
--demo                 périphériques simulés (souris 8K, clavier Hall Effect)
--list                 inventaire des périphériques et de leurs capacités
--setup                relancer l'assistant de configuration
--background           démarrer dans la zone de notification
--check-update         vérifier la dernière version publiée
--print-udev-rules     afficher les règles (option --uinput)
--install-udev         installer les règles via pkexec
--software             rendu logiciel (ni Vulkan ni OpenGL)
```

## Architecture

```
crates/
  openmkey-core/      bibliothèque sans interface
    model.rs          Capabilities, DeviceState, Setting
    device.rs         traits Device, MouseDevice, KeyboardDevice, Driver
    registry.rs       base VID:PID → fabricant, modèle, pilote
    hid.rs            hidapi (backend hidraw pur Rust), journal du trafic
    manager.rs        énumération, sondage
    hotplug.rs        branchement à chaud (socket netlink bloquant)
    drivers/          atk, hidpp, razer, via (+Vial), ratbag, openrazer, generic, demo
    udev.rs           règles udev et programme d'aide pkexec
    conflicts.rs      logiciels qui règlent la même chose
    i18n.rs           français / anglais
    profiles.rs       configuration (~/.config/openmkey/config.json)
    appwatch.rs       application active
    macros.rs         macros : représentation, encodeurs, lecture uinput
  openmkey-ui/        binaire « openmkey »
    ui/*.slint        design system M3 Expressive, pages, assistant
    src/worker.rs     thread d'E/S (l'interface ne bloque jamais)
    src/update.rs     mises à jour GitHub (vérification SHA-256)
    src/system.rs     autostart, menu (Gear Lever, AppImageLauncher), instance unique
    src/desktop_theme.rs  thème KDE (portail XDG, kdeglobals)
    src/tray.rs       zone de notification (StatusNotifierItem)
    lang/en/          traduction anglaise de l'interface (.po)
```

Pour ajouter un fabricant : implémentez `Driver::probe` et `Device` dans `drivers/`, enregistrez le pilote
dans `drivers::build` et ses VID:PID dans `registry.rs`. Les règles udev suivent automatiquement.

## Compilation

```sh
pip install ziglang cargo-zigbuild     # pour viser glibc 2.17
cargo test --workspace
scripts/check-translations.py          # toutes les chaînes ont leur traduction anglaise
./packaging/build-appimage.sh          # → dist/OpenMKey-<version>-x86_64.AppImage (+ .sha256)
```

Chaque tag `vX.Y.Z` déclenche GitHub Actions, qui compile l'AppImage et la joint à la release.
`scripts/publier-github.sh` publie le dépôt et la release depuis un terminal.

## Crédits

GPL-3.0-or-later. Faits protocolaires issus de :
- [madr](https://github.com/dkbednarczyk/madr) (Apache-2.0) ;
- [python-pulsar-mouse-tool](https://github.com/andrewrabert/python-pulsar-mouse-tool) (MIT) ;
- [libatk-rs](https://github.com/cyberphantom52/libatk-rs) (GPL-3.0) ;
- OpenRazer, Solaar / libratbag, QMK / VIA / Vial.

Police dérivée de Google Sans Flex (SIL OFL 1.1), icônes Material Symbols (Apache-2.0).
