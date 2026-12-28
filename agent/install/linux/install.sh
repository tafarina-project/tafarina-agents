#!/bin/sh
# Installation de l'agent d'inventaire Tafarina sous Linux x64 (CFG-63), en root, depuis le
# dossier de l'archive :
#   sudo ./install.sh --server https://tafarina.exemple.org --token sae_… [--ca /chemin/ca.pem]
# Mise à jour d'un agent installé sous l'ancien nom (saloha-agent, ADR-0033) : sans option,
#   sudo ./install.sh
# reprend sa configuration et son identité, puis retire l'ancien service : le poste n'est pas
# réenrôlé et un seul agent tourne.
# L'agent tourne sous le compte système « tafarina-agent » ; son jeton d'enrôlement est effacé de
# /etc/tafarina-agent/agent.json dès l'enrôlement réussi. Désinstaller :
#   systemctl disable --now tafarina-agent && rm -rf /opt/tafarina-agent /etc/tafarina-agent \
#     /var/lib/tafarina-agent /etc/systemd/system/tafarina-agent.service /etc/tmpfiles.d/tafarina-agent.conf
set -eu

SERVER=""
TOKEN=""
CA=""
while [ $# -gt 0 ]; do
  case "$1" in
    --server) SERVER=${2:-}; shift 2 ;;
    --token) TOKEN=${2:-}; shift 2 ;;
    --ca) CA=${2:-}; shift 2 ;;
    *) echo "Option inconnue : $1" >&2; exit 2 ;;
  esac
done

[ "$(id -u)" -eq 0 ] || { echo "À lancer en root." >&2; exit 1; }

# Ancienne installation (ADR-0033) : sa configuration et son identité sont reprises.
ANCIEN=""
if [ -f /etc/saloha-agent/agent.json ] && [ ! -f /etc/tafarina-agent/agent.json ]; then ANCIEN=oui; fi
REPRISE=""
if [ -n "$ANCIEN" ] && [ -z "$SERVER" ] && [ -z "$TOKEN" ]; then REPRISE=oui; fi

if [ -z "$REPRISE" ]; then
case "$SERVER" in
  https://*) ;;
  *) echo "Adresse HTTPS de Tafarina requise (--server https://…) : l'agent refuse http://." >&2; exit 2 ;;
esac
[ -n "$TOKEN" ] || { echo "Jeton d'enrôlement requis (--token sae_…)." >&2; exit 2; }
case "$SERVER$TOKEN" in
  *'"'* | *'\'* | *' '*) echo "Adresse ou jeton invalide." >&2; exit 2 ;;
esac
[ -z "$CA" ] || [ -r "$CA" ] || { echo "Autorité introuvable : $CA" >&2; exit 2; }
fi

here=$(cd "$(dirname "$0")" && pwd)

# Compte système dédié, sans shell ni répertoire personnel.
getent passwd tafarina-agent >/dev/null 2>&1 ||
  useradd --system --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin tafarina-agent

install -d -m 0755 /opt/tafarina-agent
install -m 0755 "$here/tafarina-agent" /opt/tafarina-agent/tafarina-agent
install -d -m 0700 -o tafarina-agent -g tafarina-agent /etc/tafarina-agent /var/lib/tafarina-agent

# L'ancien service s'arrête avant toute reprise : jamais deux agents sur le même poste.
if systemctl list-unit-files saloha-agent.service >/dev/null 2>&1; then
  systemctl disable --now saloha-agent >/dev/null 2>&1 || true
fi
# L'identité suit toujours : le poste garde son agent dans la console.
if [ -f /var/lib/saloha-agent/identity.json ] && [ ! -f /var/lib/tafarina-agent/identity.json ]; then
  install -m 0600 -o tafarina-agent -g tafarina-agent /var/lib/saloha-agent/identity.json /var/lib/tafarina-agent/identity.json
fi

umask 077
if [ -n "$REPRISE" ]; then
  # Même serveur, même autorité ; le chemin de l'autorité suit le nouveau dossier.
  sed 's#/etc/saloha-agent/#/etc/tafarina-agent/#g' /etc/saloha-agent/agent.json > /etc/tafarina-agent/agent.json
  [ ! -f /etc/saloha-agent/ca.pem ] || install -m 0644 /etc/saloha-agent/ca.pem /etc/tafarina-agent/ca.pem
else
caline=""
if [ -n "$CA" ]; then
  install -m 0644 "$CA" /etc/tafarina-agent/ca.pem
  caline=',
  "caFile": "/etc/tafarina-agent/ca.pem"'
fi

# Configuration lisible du seul compte de l'agent, qui en effacera le jeton.
umask 077
printf '{\n  "server": "%s",\n  "enrollmentToken": "%s"%s\n}\n' "$SERVER" "$TOKEN" "$caline" > /etc/tafarina-agent/agent.json
fi
chown tafarina-agent:tafarina-agent /etc/tafarina-agent/agent.json
chmod 0600 /etc/tafarina-agent/agent.json

install -m 0644 "$here/tafarina-agent.tmpfiles" /etc/tmpfiles.d/tafarina-agent.conf
systemd-tmpfiles --create /etc/tmpfiles.d/tafarina-agent.conf || true
install -m 0644 "$here/tafarina-agent.service" /etc/systemd/system/tafarina-agent.service
systemctl daemon-reload
systemctl enable --now tafarina-agent

# L'ancienne installation est retirée une fois la nouvelle démarrée.
if [ -d /etc/saloha-agent ] || [ -d /opt/saloha-agent ]; then
  rm -rf /opt/saloha-agent /etc/saloha-agent /var/lib/saloha-agent \
    /etc/systemd/system/saloha-agent.service /etc/tmpfiles.d/saloha-agent.conf
  systemctl daemon-reload
  echo "Ancien agent (saloha-agent) retiré ; son identité est reprise."
fi

echo "Agent d'inventaire installé et démarré. Journal : journalctl -u tafarina-agent"
