#!/usr/bin/env bash
# Publie OpenMKey sur GitHub en une commande :
#   1. installe l'outil GitHub (gh) s'il manque et connecte ce terminal à votre compte,
#   2. crée le dépôt « OpenMKey » s'il n'existe pas (public, description, sujets),
#   3. envoie le code source sur la branche main,
#   4. publie la release vX.Y.Z avec l'AppImage et son .sha256
#      (c'est là qu'OpenMKey cherche ses mises à jour).
#
# Utilisation, depuis le dossier du projet (ou celui où se trouve l'archive des sources) :
#   bash scripts/publier-github.sh
#
# Relancer le script ne casse rien : il complète ce qui manque.
set -euo pipefail

REPO_NAME="OpenMKey"
DESCRIPTION="Configurer souris et claviers gaming sous Linux : DPI, polling 8K, LOD, Motion Sync, boutons, macros. ATK/VXE/VGN, Pulsar, Logitech, Razer, QMK/VIA, libratbag. Rust + Slint, Material 3 Expressive, AppImage, FR/EN."
TOPICS=(linux mouse keyboard gaming-mouse dpi hid hidraw rust slint material-design appimage qmk via vial razer logitech libratbag atk vxe)

bleu() { printf '\n\033[1;34m==> %s\033[0m\n' "$*"; }
ok() { printf '\033[1;32m✔ %s\033[0m\n' "$*"; }
erreur() { printf '\033[1;31m✘ %s\033[0m\n' "$*" >&2; exit 1; }

# ---------------------------------------------------------------- projet
bleu "Recherche du projet"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT=""
for d in "$PWD" "$HERE/.." "$HERE"; do
  if [ -f "$d/Cargo.toml" ] && grep -q openmkey-core "$d/Cargo.toml" 2>/dev/null; then PROJECT="$(cd "$d" && pwd)"; break; fi
done
if [ -z "$PROJECT" ]; then
  DL="${XDG_DOWNLOAD_DIR:-$HOME/Téléchargements}"; [ -d "$DL" ] || DL="$HOME/Downloads"
  ARCHIVE="$(ls -t "$PWD"/openmkey-*-src.tar.gz "$DL"/openmkey-*-src.tar.gz 2>/dev/null | head -1 || true)"
  [ -n "$ARCHIVE" ] || erreur "Projet introuvable : lancez ce script depuis le dossier du projet OpenMKey."
  mkdir -p "$HOME/Projets"
  tar xzf "$ARCHIVE" -C "$HOME/Projets"
  PROJECT="$HOME/Projets/openmkey"
fi
cd "$PROJECT"
VERSION="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
TAG="v$VERSION"
ok "Projet : $PROJECT (version $VERSION)"

# ---------------------------------------------------------------- gh
bleu "Outil GitHub (gh)"
if ! command -v gh >/dev/null; then
  if command -v apt >/dev/null; then sudo apt install -y gh
  elif command -v dnf >/dev/null; then sudo dnf install -y gh
  elif command -v pacman >/dev/null; then sudo pacman -S --noconfirm github-cli
  elif command -v zypper >/dev/null; then sudo zypper install -y gh
  else erreur "Installez « gh » (https://cli.github.com) puis relancez."; fi
fi
gh auth status >/dev/null 2>&1 || gh auth login --web --git-protocol https
OWNER="$(gh api user -q .login)"
ok "Connecté en tant que $OWNER"
if [ "$OWNER" != "aurelienchartier29-netizen" ]; then
  echo "Attention : la recherche de mises à jour pointe vers aurelienchartier29-netizen/OpenMKey (crates/openmkey-ui/src/update.rs)."
fi

# ---------------------------------------------------------------- git
bleu "Configuration de Git"
if [ -z "$(git config --global user.name || true)" ]; then git config --global user.name "$OWNER"; fi
if [ -z "$(git config --global user.email || true)" ]; then
  ID="$(gh api user -q .id)"; git config --global user.email "${ID}+${OWNER}@users.noreply.github.com"
fi
[ -d .git ] || git init -q -b main
git add -A
git diff --cached --quiet || git commit -q -m "OpenMKey $VERSION"
git branch -M main
ok "Commit prêt"

# ---------------------------------------------------------------- dépôt
bleu "Dépôt $OWNER/$REPO_NAME"
if ! gh repo view "$OWNER/$REPO_NAME" >/dev/null 2>&1; then
  gh repo create "$OWNER/$REPO_NAME" --public --description "$DESCRIPTION"
  ok "Dépôt créé"
fi
gh repo edit "$OWNER/$REPO_NAME" --description "$DESCRIPTION" $(printf -- '--add-topic %s ' "${TOPICS[@]}") >/dev/null
git remote get-url origin >/dev/null 2>&1 || git remote add origin "https://github.com/$OWNER/$REPO_NAME.git"
git push -u origin main
git tag -f "$TAG" >/dev/null
git push -f origin "$TAG"
ok "Code et tag $TAG envoyés"

# ---------------------------------------------------------------- release
bleu "Release $TAG"
APPIMAGE="$(ls -t "$PROJECT"/dist/OpenMKey-"$VERSION"-x86_64.AppImage "$HERE"/OpenMKey-"$VERSION"-x86_64.AppImage \
  "${XDG_DOWNLOAD_DIR:-$HOME/Téléchargements}"/OpenMKey-"$VERSION"-x86_64.AppImage "$HOME"/Downloads/OpenMKey-"$VERSION"-x86_64.AppImage 2>/dev/null | head -1 || true)"
NOTES="$(awk -v v="## $VERSION" 'index($0,v)==1{f=1;next} /^## /{f=0} f' CHANGELOG.md)"
if ! gh release view "$TAG" -R "$OWNER/$REPO_NAME" >/dev/null 2>&1; then
  gh release create "$TAG" -R "$OWNER/$REPO_NAME" --title "OpenMKey $VERSION" --notes "$NOTES"
fi
if [ -n "$APPIMAGE" ]; then
  NAME="$(basename "$APPIMAGE")"
  TMP="$(mktemp -d)"; cp "$APPIMAGE" "$TMP/$NAME"
  (cd "$TMP" && sha256sum "$NAME" > "$NAME.sha256")
  gh release upload "$TAG" -R "$OWNER/$REPO_NAME" --clobber "$TMP/$NAME" "$TMP/$NAME.sha256"
  ok "AppImage publiée : https://github.com/$OWNER/$REPO_NAME/releases/tag/$TAG"
else
  echo "AppImage introuvable ici : GitHub Actions la compile et la joint à la release (≈ 15 min)."
  echo "Suivi : https://github.com/$OWNER/$REPO_NAME/actions"
fi
ok "Terminé : https://github.com/$OWNER/$REPO_NAME"
