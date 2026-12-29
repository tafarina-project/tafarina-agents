#!/usr/bin/env bash
# Éprouve l'archive Linux sur une machine jetable (exécuteur de CI, conteneur avec systemd), en root :
#   scripts/essai-installation.sh <tafarina-agent-X-linux-x64.tar.gz> <serveur_essai>
# contre une Tafarina simulée (agent/examples/serveur_essai.rs) : installation neuve, puis reprise d'un
# agent installé sous l'ancien nom. Refuse une machine qui porte déjà un agent.
set -euo pipefail

archive=$(realpath "$1")
serveur=$(realpath "$2")
[ "$(id -u)" -eq 0 ] || { echo "À lancer en root." >&2; exit 1; }
for dossier in /etc/tafarina-agent /etc/saloha-agent; do
  [ ! -e "$dossier" ] || { echo "$dossier existe : cette machine porte déjà un agent." >&2; exit 1; }
done

essai=$(mktemp -d)
"$serveur" "$essai" &
trap 'kill %1; rm -rf "$essai"' EXIT
tar -C "$essai" -xzf "$archive"
installateur=$(echo "$essai"/tafarina-agent-*/install.sh)

echec() { echo "ÉCHEC : $1" >&2; journalctl -u tafarina-agent --no-pager | tail -20 >&2; cut -c1-600 "$essai/requetes.jsonl" >&2; exit 1; }
verifie() { local quoi=$1; shift; "$@" || echec "$quoi"; echo "ok : $quoi"; }
attend() { for _ in $(seq 150); do ! "$@" || return 0; sleep 0.2; done; return 1; }
recu() { grep -q "\"path\":\"/api/agent/$1\"" "$essai/requetes.jsonl"; }
sans() { ! grep -rq "$1" "${@:2}"; }
droits() { [ "$(stat -c '%a %U' "$1")" = "$2 tafarina-agent" ]; }
journal() { journalctl -u tafarina-agent --no-pager -o cat | grep -q "$1"; }
identite=/var/lib/tafarina-agent/identity.json

attend test -s "$essai/adresse.txt" || echec "serveur d'essai muet"
adresse=$(cat "$essai/adresse.txt")

echo "== Installation neuve"
"$installateur" --server "$adresse" --token sae_essai --ca "$essai/ca.pem"
verifie "enrôlement reçu" attend recu enroll
verifie "rapport reçu" attend recu report
verifie "rapport au journal" attend journal "Rapport déposé"
verifie "service actif" systemctl is-active --quiet tafarina-agent
verifie "service sous le compte dédié" test "$(ps -o user:20= -C tafarina-agent | tr -d ' ')" = tafarina-agent
verifie "jeton effacé de la configuration" sans sae_ /etc/tafarina-agent
verifie "configuration en 0600" droits /etc/tafarina-agent/agent.json 600
verifie "identité en 0600" droits "$identite" 600
verifie "ni jeton ni secret au journal" bash -c '! journalctl -u tafarina-agent --no-pager | grep -qE "sae_|saa_"'
verifie "inventaire rempli" python3 - "$essai/requetes.jsonl" <<'PY'
import json, sys
rapport = [json.loads(l) for l in open(sys.argv[1])][-1]
corps = rapport["body"]
assert rapport["agent"] == "Agent 42", rapport["agent"]
assert corps["hostname"] and corps["operatingSystem"] and corps["interfaces"] and corps["software"] and corps["services"], [c for c in corps if not corps[c]]
print(corps["operatingSystem"], "|", corps["kind"], "|", corps["manufacturer"], "|", corps["model"], "| série lue :", bool(corps["serialNumber"]),
      "|", len(corps["interfaces"]), "interfaces,", len(corps["software"]), "logiciels,", len(corps["services"]), "services")
PY
systemctl stop tafarina-agent
verifie "arrêt propre" test "$(systemctl show -p Result --value tafarina-agent)" = success

echo "== Reprise d'un agent installé sous l'ancien nom"
systemctl disable --quiet tafarina-agent
install -d /etc/saloha-agent /var/lib/saloha-agent
mv "$identite" /var/lib/saloha-agent/identity.json
rm -rf /etc/tafarina-agent /var/lib/tafarina-agent
cp "$essai/ca.pem" /etc/saloha-agent/ca.pem
printf '{ "server": "%s", "caFile": "/etc/saloha-agent/ca.pem" }' "$adresse" > /etc/saloha-agent/agent.json
: > "$essai/requetes.jsonl"
"$installateur"
verifie "rapport reçu" attend recu report
verifie "aucun nouvel enrôlement" sans agent/enroll "$essai/requetes.jsonl"
verifie "identité reprise en 0600" droits "$identite" 600
verifie "ancienne installation retirée" test ! -e /etc/saloha-agent -a ! -e /var/lib/saloha-agent
verifie "service actif" systemctl is-active --quiet tafarina-agent

systemctl disable --now --quiet tafarina-agent
rm -rf /opt/tafarina-agent /etc/tafarina-agent /var/lib/tafarina-agent /etc/systemd/system/tafarina-agent.service /etc/tmpfiles.d/tafarina-agent.conf
echo "Installation éprouvée."
