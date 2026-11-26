# Sécurité d'OpenMKey

Ce document résume ce qu'OpenMKey a le droit de faire sur votre système et sur vos périphériques.

## Pas de root pour l'application

L'interface d'OpenMKey ne s'exécute jamais en root : lancée en root, elle s'arrête avec un message.
L'accès aux périphériques passe par des règles udev qui ajoutent `TAG+="uaccess"`. systemd-logind
(ou elogind) donne alors l'accès à la personne connectée à la session, et à personne d'autre.

OpenMKey n'utilise jamais `MODE="0666"`, `chmod 666` ni `chmod a+w`. L'ancienne option
« Compatibilité sans logind » de la version 1.1 a été supprimée.

## Une seule action root : l'installation des règles udev

Pour installer les règles, OpenMKey lance `pkexec <OpenMKey> --udev-helper install`. Polkit demande
alors le mot de passe administrateur. Ce petit programme d'aide fait le minimum :

- il n'accepte que trois commandes fixes : `install`, `install --uinput` et `uninstall` ;
- il génère lui-même les règles, sans rien lire de l'extérieur ;
- il les vérifie ligne par ligne avec une liste blanche, et refuse tout `MODE`, `RUN`, `PROGRAM`,
  `GROUP`, `OWNER` ou `IMPORT` ;
- il n'écrit que dans un chemin fixe, `/etc/udev/rules.d/70-openmkey.rules`. Il passe par un fichier
  temporaire créé avec `O_NOFOLLOW`, le relit, le vérifie de nouveau, puis le renomme ;
- il lance `udevadm` directement, avec son chemin absolu et un environnement vidé, jamais au travers
  d'un shell.

Sans polkit, vous pouvez installer les règles à la main :

```sh
openmkey --print-udev-rules | sudo tee /etc/udev/rules.d/70-openmkey.rules
sudo udevadm control --reload-rules && sudo udevadm trigger --subsystem-match=hidraw
```

## Écritures vers les périphériques

- **Valeurs vérifiées.** Chaque réglage est comparé aux limites que l'appareil annonce : DPI entre
  le minimum et le maximum (arrondi au pas de l'appareil), fréquence de rapport présente dans la liste
  de l'appareil, numéro de palier, de bouton ou de profil existant. Toute valeur hors limites est
  refusée avant d'atteindre le pilote.
- **Rien d'inutile.** Une valeur déjà en place n'est pas réécrite. Un profil n'envoie que les champs
  qui diffèrent de l'état lu sur l'appareil.
- **Débit limité.** Au plus 60 rapports par seconde et par appareil. Les mouvements de curseur sont
  regroupés : seule la dernière valeur est écrite.
- **Relecture et retour arrière.** Après chaque écriture, l'appareil est relu et la valeur comparée.
  L'ancienne valeur est gardée en mémoire : « Annuler » dans la notification la rétablit. « Restaurer
  les valeurs d'origine » remet les valeurs lues à l'ouverture.
- **Jamais de mise à jour de firmware.** OpenMKey n'envoie aucune commande non documentée. La console
  HID, qui envoie des trames brutes, n'apparaît qu'en mode développeur.
- **Périphérique ouvert à la demande.** Le nœud hidraw est ouvert pour une série de commandes, puis
  refermé. OpenMKey ne garde aucun périphérique ouvert pendant qu'il ne fait rien.

## Cohabitation avec TuxRGB (OpenRGB)

L'éclairage RGB appartient à TuxRGB : effets, couleurs du corps, du logo, des zones et des claviers,
luminosité, synchronisation. OpenMKey n'a ni page d'éclairage ni commande d'éclairage.

- Seules exceptions : la couleur de la LED du capteur, sous la souris, et les couleurs des paliers DPI.
- Pour les souris ATK/VXE/VGN, le pilote refuse toute écriture dans les champs d'éclairage de
  l'EEPROM (effet, luminosité, vitesse, activation, minuterie d'extinction des LED). Ce n'est pas
  qu'une règle de l'interface : le pilote lui-même bloque ces écritures. Des tests le vérifient sur un
  appareil simulé.
- Les écritures sont ponctuelles, au moment où vous changez un réglage, jamais en boucle.
- OpenMKey ne touche pas à l'éclairage à la mise en veille ni à l'extinction.
- TuxRGB et OpenRGB peuvent rester ouverts sans aucun avertissement. OpenMKey prévient seulement, sans
  rien bloquer, quand un logiciel règle la même chose que lui : Piper/ratbagd, OpenRazer, Polychromatic,
  Solaar, ou un logiciel Windows du fabricant lancé avec Wine.

## Mises à jour

- OpenMKey ne télécharge que depuis les releases GitHub de ce dépôt
  (`github.com/aurelienchartier29-netizen/OpenMKey`). Toute autre adresse est refusée. GitHub redirige
  ensuite le téléchargement vers son propre serveur de fichiers.
- Le fichier `.sha256` publié avec l'AppImage est obligatoire. Sans lui, l'installation automatique est
  refusée.
- L'AppImage téléchargée doit avoir exactement la taille annoncée, la même somme SHA-256 et la signature
  AppImage de type 2. Elle ne remplace l'ancienne qu'après toutes ces vérifications, par un renommage
  atomique.
- Les variables de test (`OPENMKEY_DEV_UPDATE_URL`, `OPENMKEY_DEV_PRETEND_VERSION`) n'existent que dans
  les compilations de développement.

## Données locales

La configuration est enregistrée dans `~/.config/openmkey/config.json`. OpenMKey n'envoie aucune
donnée sur Internet. La seule connexion est la vérification des mises à jour sur GitHub, que vous
pouvez désactiver dans les Paramètres.

## Signaler un problème

Ouvrez une issue sur GitHub. Pour une faille, n'y mettez pas de détails exploitables : demandez d'abord
un moyen de contact privé.
