# Agent d'inventaire Tafarina

> Les agents de [Tafarina](https://github.com/tafarina-project/tafarina), la plateforme ITIL libre. Ce dépôt porte l'agent d'inventaire ; le serveur qui reçoit ses rapports est dans le dépôt du produit.

Service écrit en Rust qui envoie l'inventaire d'un poste Windows x64 ou Linux x64 à Tafarina (sas de
staging), en HTTPS sortant, sur le réseau de l'organisation. Aucune donnée d'utilisateur.

- **Discret** : sous Linux, 2,3 Mo de mémoire en attente et 8,4 Mo au plus haut d'un relevé, qui dure
  environ 50 millisecondes.
- **Autonome** : un seul fichier de 3,3 Mo, rien d'autre à installer. Sous Linux, il ne dépend pas de la
  distribution.
- **Fermé** : il appelle Tafarina et n'ouvre aucun port.

La version 1.4.0 était en C#. [Pourquoi Rust, et les mesures des deux
versions](https://github.com/tafarina-project/tafarina-agents/blob/main/docs/agent-d-inventaire.md#pourquoi-rust).

Documentation complète (architecture, flux, données collectées, sécurité, dépannage) :
https://github.com/tafarina-project/tafarina-agents/blob/main/docs/agent-d-inventaire.md

## Vérifier l'archive

```bash
sha256sum -c SHA256SUMS --ignore-missing
gh attestation verify tafarina-agent-<version>-linux-x64.tar.gz --repo tafarina-project/tafarina-agents
```

## Installer

Il faut l'adresse HTTPS de Tafarina et un jeton d'enrôlement (Configuration › Découverte ›
Agents d'inventaire, gestionnaire du périmètre).

Linux, en root, dans le dossier de l'archive :

```bash
sudo ./install.sh --server https://tafarina.exemple.org --token sae_... [--ca /chemin/autorite.pem]
journalctl -u tafarina-agent -f
```

Windows, dans PowerShell en administrateur, dans le dossier de l'archive :

```powershell
.\install.ps1 -Server https://tafarina.exemple.org -Token sae_... [-CaFile C:\chemin\autorite.pem]
```

`tafarina-agent inventory` affiche le rapport qui serait envoyé, sans rien envoyer ;
`tafarina-agent once` fait un cycle et rend 0 si le rapport est déposé.

Licence : AGPL-3.0 (fichier LICENSE).

## Construire et tester

```bash
(cd agent && cargo test)
bash scripts/publier-agent.sh 0.0.0-essai publication
```

Rust par `rustup` (version dans `agent/rust-toolchain.toml`), `musl-tools` et `gcc-mingw-w64-x86-64`. Les archives et leurs sommes SHA-256 sont produites dans `publication/`.

## Licence

AGPLv3, comme Tafarina. Voir [`LICENSE`](LICENSE).
