#!/usr/bin/env bash
# Construit les archives de l'agent d'inventaire (CFG-64) et leurs sommes SHA-256 :
#   bash scripts/publier-agent.sh <version> <dossier>
#   bash scripts/publier-agent.sh vX.Y.Z publication
# Produit dans <dossier> :
#   tafarina-agent-<version>-linux-x64.tar.gz  binaire, install.sh, unité systemd, règle tmpfiles
#   tafarina-agent-<version>-win-x64.zip       tafarina-agent.exe, install.ps1
#   SHA256SUMS                               sommes des deux archives (sha256sum -c SHA256SUMS)
# Chaque archive porte aussi LICENSE et le README de l'agent. Lancé par
# .github/workflows/agent.yml ; utilisable tel quel en local (SDK .NET 11, tar, python3).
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

for rid in linux-x64 win-x64; do
  nom="tafarina-agent-$version-$rid"
  dossier="$travail/$nom"
  dotnet publish "$racine/agent/SAloha.Agent" -c Release -r "$rid" -p:Version="$version" -o "$travail/binaire-$rid" -nologo -v q
  mkdir -p "$dossier"
  cp "$racine/LICENSE" "$racine/agent/README.md" "$dossier/"
  if [ "$rid" = linux-x64 ]; then
    cp "$travail/binaire-$rid/tafarina-agent" "$dossier/"
    cp "$racine/agent/install/linux/install.sh" "$racine/agent/install/linux/tafarina-agent.service" \
       "$racine/agent/install/linux/tafarina-agent.tmpfiles" "$dossier/"
    chmod 0644 "$dossier"/*
    chmod 0755 "$dossier" "$dossier/tafarina-agent" "$dossier/install.sh"
    tar -C "$travail" --owner=0 --group=0 --numeric-owner -czf "$sortie/$nom.tar.gz" "$nom"
  else
    cp "$travail/binaire-$rid/tafarina-agent.exe" "$racine/agent/install/windows/install.ps1" "$dossier/"
    (cd "$travail" && python3 -m zipfile -c "$sortie/$nom.zip" "$nom")
  fi
done

(cd "$sortie" && sha256sum "tafarina-agent-$version-linux-x64.tar.gz" "tafarina-agent-$version-win-x64.zip" > SHA256SUMS && cat SHA256SUMS)
