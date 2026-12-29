#!/usr/bin/env bash
# Construit les archives de l'agent d'inventaire (CFG-64) et leurs sommes SHA-256 :
#   bash scripts/publier-agent.sh <version> <dossier>
#   bash scripts/publier-agent.sh vX.Y.Z publication
# Produit dans <dossier> :
#   tafarina-agent-<version>-linux-x64.tar.gz  binaire, install.sh, unité systemd, règle tmpfiles
#   tafarina-agent-<version>-win-x64.zip       tafarina-agent.exe, install.ps1
#   SHA256SUMS                               sommes des deux archives (sha256sum -c SHA256SUMS)
# Chaque archive porte aussi LICENSE et le README de l'agent. Lancé par
# .github/workflows/ci.yml ; utilisable tel quel en local (Rust par rustup, musl-tools,
# gcc-mingw-w64-x86-64, tar, python3). Le binaire Linux, lié statiquement à musl, ne dépend
# d'aucune bibliothèque du poste.
set -euo pipefail

version=${1:?version attendue (vX.Y.Z ou X.Y.Z)}
sortie=${2:?dossier de sortie attendu}
version=${version#v}
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$ ]] || { echo "Version illisible : $version" >&2; exit 2; }

racine=$(cd "$(dirname "$0")/.." && pwd)
travail=$(mktemp -d)
trap 'rm -rf "$travail"' EXIT
mkdir -p "$sortie"
sortie=$(cd "$sortie" && pwd)

cd "$racine/agent"
export TAFARINA_AGENT_VERSION=$version
cargo build --release --locked --quiet --target x86_64-unknown-linux-musl --target x86_64-pc-windows-gnu
binaires=${CARGO_TARGET_DIR:-$racine/agent/target}

for rid in linux-x64 win-x64; do
  nom="tafarina-agent-$version-$rid"
  dossier="$travail/$nom"
  mkdir -p "$dossier"
  cp "$racine/LICENSE" "$racine/README.md" "$dossier/"
  if [ "$rid" = linux-x64 ]; then
    cp "$binaires/x86_64-unknown-linux-musl/release/tafarina-agent" "$dossier/"
    cp "$racine/agent/install/linux/install.sh" "$racine/agent/install/linux/tafarina-agent.service" \
       "$racine/agent/install/linux/tafarina-agent.tmpfiles" "$dossier/"
    chmod 0644 "$dossier"/*
    chmod 0755 "$dossier" "$dossier/tafarina-agent" "$dossier/install.sh"
    tar -C "$travail" --owner=0 --group=0 --numeric-owner -czf "$sortie/$nom.tar.gz" "$nom"
  else
    cp "$binaires/x86_64-pc-windows-gnu/release/tafarina-agent.exe" "$racine/agent/install/windows/install.ps1" "$dossier/"
    (cd "$travail" && python3 -m zipfile -c "$sortie/$nom.zip" "$nom")
  fi
done

(cd "$sortie" && sha256sum "tafarina-agent-$version-linux-x64.tar.gz" "tafarina-agent-$version-win-x64.zip" > SHA256SUMS && cat SHA256SUMS)
