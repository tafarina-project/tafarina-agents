# 🛰️ Agent d'inventaire

> Petit service installé sur les postes que la découverte sans agent n'interroge pas (pare-feu
> entrant, pas de compte WinRM ou SSH) : il relève l'inventaire du poste et l'envoie à
> Tafarina, qui le range au **sas de staging** comme tout actif découvert. Il **appelle, il
> n'écoute pas**, ne collecte **aucune donnée d'utilisateur** et ne parle qu'en **HTTPS**, sur
> le réseau de l'organisation (sur site ou par son VPN). Règles : [CFG-58 à
> CFG-64](https://github.com/tafarina-project/tafarina/blob/main/docs/reference/processus/gestion-de-la-configuration.md#5-règles-de-gestion) ; décision :
> [ADR-0034](https://github.com/tafarina-project/tafarina/blob/main/docs/decisions/adr-0034-agent-d-inventaire-en-rust.md).

<sub>[← Gestion de la configuration](https://github.com/tafarina-project/tafarina/blob/main/docs/reference/processus/gestion-de-la-configuration.md) · [Exploitation](https://github.com/tafarina-project/tafarina/blob/main/docs/reference/exploitation.md) · [Sécurité](https://github.com/tafarina-project/tafarina/blob/main/docs/reference/securite.md) · [Architecture](https://github.com/tafarina-project/tafarina/blob/main/docs/reference/architecture.md)</sub>

## 1. En bref

| | |
|---|---|
| **Pour quoi** | Inventorier les postes (portables, postes d'un site, serveurs fermés) que le balayage, SNMP, l'annuaire, SSH ou WinRM ne voient pas en entier |
| **Ce qu'il envoie** | Nom, système, type, constructeur, modèle, numéro de série, interfaces réseau, logiciels installés, services démarrés ([§ 4](#4-données-collectées)) |
| **Où ça va** | Au sas du périmètre de son jeton, source « Agent » ; rapproché, signalé en Shadow IT ou en fin de support comme le reste ; **rien n'entre dans la CMDB** sans validation ([CFG-40, CFG-41](https://github.com/tafarina-project/tafarina/blob/main/docs/reference/processus/gestion-de-la-configuration.md#5-règles-de-gestion)) |
| **Quand** | Au démarrage du service, puis à l'intervalle du périmètre : 24 heures par défaut, de 1 à 168, avec un aléa de 10 % ([CFG-61](https://github.com/tafarina-project/tafarina/blob/main/docs/reference/processus/gestion-de-la-configuration.md#5-règles-de-gestion)) |
| **Plateformes** | Windows x64 (service sous `LocalService`) et Linux x64 (unité systemd sous un compte dédié) ; exécutable autonome de 3,3 Mo, écrit en Rust, sans rien à installer d'autre. Celui de Linux est lié statiquement : il ne dépend ni de la distribution ni de sa version |
| **Côté Tafarina** | Un gestionnaire crée les jetons d'enrôlement, suit les agents et règle la fréquence (Configuration › Découverte, onglet « Agents d'inventaire », [CFG-58 à CFG-62](https://github.com/tafarina-project/tafarina/blob/main/docs/reference/processus/gestion-de-la-configuration.md#5-règles-de-gestion)) ; la console signale les agents silencieux ou en retard de version |
| **Preuve NIS 2** | L'état de la découverte (agents actifs et silencieux compris) se joint aux exigences de recensement et de maintien en condition ([NIS-25](https://github.com/tafarina-project/tafarina/blob/main/docs/reference/processus/conformite-nis2.md#5-règles-de-gestion)) |

### Pourquoi Rust

L'agent tourne en permanence sur chaque poste de l'organisation, pour un travail d'une fraction de
seconde par jour. Ce qu'il occupe le reste du temps compte donc plus que tout, et se multiplie par le
nombre de postes. Jusqu'à la 1.4.0, il était en C#, le langage de l'API, pour ne pas en ajouter un second
au dépôt du produit. Il a son propre dépôt depuis le 2026-12-28 et ne partage aucun code avec l'API :
cette raison est tombée, et il restait le poids de l'environnement .NET embarqué sur chaque poste.

| Sous Linux | 1.4.0 (C#, .NET) | 1.4.1 (Rust) | Gain |
|---|---:|---:|---:|
| **Mémoire du service en attente** | 96 Mo | **2,3 Mo** | **40 fois moins** |
| Mémoire au plus haut d'un relevé | 73 Mo | 8,4 Mo | 9 fois moins |
| Temps de processeur d'un relevé | 149 ms | 20 ms | 7 fois moins |
| Durée d'un relevé | 140 ms | 48 ms | 3 fois moins |
| Taille du binaire | 40,7 Mo | 3,3 Mo | 12 fois moins |
| Archive Linux | 34,8 Mo | 1,6 Mo | 22 fois moins |
| Archive Windows | 35,3 Mo | 1,3 Mo | 27 fois moins |

<sub>Mesuré le 2026-12-29 sur un même poste (Ubuntu 26.04, Ryzen 9 7940HS), médianes de 15 à 20 relevés par
version avec `tafarina-agent inventory`. Le service en attente est mesuré une fois, avant son premier
relevé. Mémoire et temps n'ont pas été mesurés sous Windows.</sub>

Le changement ne demande rien à qui l'a déjà installé : mêmes commandes, même configuration, même
identité, même rapport. En contrepartie, contribuer à l'agent demande de connaître Rust, et une correction
de la collecte se reporte à la main entre l'agent et les collecteurs SSH et WinRM de l'API. La décision
complète est l'[ADR-0034](https://github.com/tafarina-project/tafarina/blob/main/docs/decisions/adr-0034-agent-d-inventaire-en-rust.md).

## 2. Architecture

```mermaid
flowchart LR
    subgraph Poste["Poste de l'organisation"]
        direction TB
        SVC["Service tafarina-agent<br/>(LocalService ou compte tafarina-agent)"]
        COL["Collecte<br/>registre, SMBIOS / os-release, DMI,<br/>paquets, services, interfaces"]
        CAL["Calendrier<br/>intervalle ± 10 %,<br/>nouvel essai 5 min → 1 h"]
        ID["Identité d'agent<br/>DPAPI machine / fichier 0600"]
        CFG["agent.json<br/>adresse HTTPS, jeton, autorité"]
        SVC --> COL
        SVC --> CAL
        SVC --> ID
        SVC --> CFG
    end
    subgraph SA["Tafarina (réseau de l'organisation)"]
        direction TB
        ENR["POST /api/agent/enroll<br/>jeton sae_… → identité saa_…"]
        REP["POST /api/agent/report<br/>Authorization: Agent id.secret"]
        ME["MatchingEngine<br/>rapprochement, Shadow IT, obsolescence"]
        SAS[("Sas de staging<br/>source « Agent »")]
        CMDB[("CMDB")]
        GES["Gestionnaire<br/>jetons, agents, intervalle"]
        ENR --> SAS
        REP --> ME --> SAS
        SAS -- "validation d'un gestionnaire" --> CMDB
        GES -. "crée le jeton, révoque" .-> ENR
    end
    SVC -- "HTTPS sortant seulement" --> ENR
    SVC -- "HTTPS sortant seulement" --> REP
```

L'agent est écrit en Rust, dans `agent/`, sans rien partager avec l'API : il n'en connaît que les
deux routes (ADR-0034).

| Fichier | Rôle |
|---|---|
| `src/main.rs` | Commandes `run` (service), `once`, `inventory`, `version` ([§ 6](#6-installation-et-commandes)) |
| `src/service.rs` | Le service (service Windows, unité systemd `Type=notify`) : un cycle au démarrage, puis au rythme du calendrier |
| `src/runner.rs` | Un cycle : lire la configuration, s'enrôler s'il le faut, relever l'inventaire, le déposer ; décider du délai suivant |
| `src/config.rs` | Lecture et contrôle de `agent.json` (HTTPS obligatoire) ; effacement du jeton après l'enrôlement |
| `src/identity.rs` | Identité d'agent : chiffrée par DPAPI à la portée de la machine (Windows), fichier créé en 0600 (Linux) |
| `src/api.rs` | Client HTTPS : enrôlement, rapport, classement des réponses |
| `src/tls.rs` | Certificat du serveur : validé par le système ou par l'autorité fournie |
| `src/schedule.rs` | Intervalle à 10 % près, nouvelles tentatives à délai croissant, délai d'un 429, échéance qui court pendant la veille |
| `src/journal.rs` | Journal : sortie standard et journald, journal des événements de Windows |
| `src/inventory/` | Collecte : commune (`mod.rs`), Linux, Windows, lecture de la table SMBIOS (`smbios.rs`) |
| `examples/serveur_essai.rs` | Tafarina simulée, pour les essais d'installation |
| `README.md` | Le README joint aux archives : vérifier, installer, commandes |
| `agent/install/` | Installation : `linux/install.sh`, unité `tafarina-agent.service`, règle `tafarina-agent.tmpfiles` ; `windows/install.ps1` |
| `scripts/publier-agent.sh`, `.github/workflows/ci.yml` | Archives, sommes SHA-256 et attestation de provenance, jointes à chaque release (CFG-64) |
| `scripts/essai-installation.sh`, `.ps1` | Installation neuve et reprise de l'ancien nom, éprouvées sur une machine jetable |

## 3. Flux

### 3.1 Enrôlement puis premier rapport

```mermaid
sequenceDiagram
    autonumber
    actor G as Gestionnaire
    participant UI as Tafarina (interface)
    participant I as Installation (admin du poste)
    participant A as Agent
    participant API as API Tafarina
    G->>UI: Crée un jeton d'enrôlement pour le périmètre (durée, usages)
    UI-->>G: sae_… affiché une seule fois
    G->>I: Transmet l'adresse HTTPS et le jeton (déploiement)
    I->>A: install.sh / install.ps1 : agent.json, service démarré
    A->>A: Relève l'inventaire
    A->>API: POST /api/agent/enroll {token, hostname, système, version}
    API-->>A: 201 {agentId, secret saa_…, intervalHours}
    A->>A: Garde l'identité (DPAPI / 0600), efface le jeton de agent.json
    A->>API: POST /api/agent/report (Authorization: Agent id.secret)
    API->>API: Rapprochement, sas du périmètre (source « Agent »)
    API-->>A: 200 {intervalHours}
    A->>A: Prochain envoi : intervalle ± 10 %
```

Le jeton d'enrôlement ne dépose jamais de rapport ; l'identité d'agent ne sert qu'à déposer
ceux d'un poste, dans un périmètre. Réenrôlé dans le même périmètre (nouveau jeton, même
nom), le poste remplace son identité précédente, révoquée, et garde son actif du sas
([CFG-59](https://github.com/tafarina-project/tafarina/blob/main/docs/reference/processus/gestion-de-la-configuration.md#5-règles-de-gestion)).

### 3.2 Cycle et réponses de l'API

```mermaid
stateDiagram-v2
    [*] --> Cycle: démarrage du service
    Cycle --> Attente: 200 — intervalle ± 10 %
    Cycle --> Attente: réseau, certificat, 5xx — 5, 10, 20, 40 min, puis 1 h
    Cycle --> Attente: 429 — délai Retry-After (1 min au moins)
    Cycle --> Attente: 400, 413 — intervalle (le rapport ne passera pas tel quel)
    Cycle --> Cycle: 401 avec un jeton dans agent.json — identité effacée, réenrôlement
    Cycle --> Attente: 401 sans jeton, jeton refusé, configuration invalide — 1 h
    Attente --> Cycle
```

| Réponse | Ce que fait l'agent | Journal |
|---|---|---|
| 200 | Prochain rapport à l'intervalle rendu par l'API, à 10 % près | « Rapport déposé (n logiciels, n services) ; prochain dans x h » |
| Réseau absent, nom introuvable, certificat refusé, délai dépassé, 5xx | Nouvel essai dans 5 min, puis 10, 20, 40, et 1 h ensuite ; remis à zéro au premier succès. Aucun relevé mis en file : chaque essai envoie un relevé du moment | Avertissement avec le motif, sans contenu |
| 429 | Attend le délai `Retry-After` de l'API (au moins une minute) : deux rapports à moins de 30 minutes, ou trop d'enrôlements refusés depuis l'adresse | Avertissement |
| 400, 413 | Attend l'intervalle : le même rapport serait refusé de même | Erreur avec le motif de l'API |
| 401 au rapport | Identité révoquée ou remplacée : elle est effacée ; avec un jeton dans la configuration, réenrôlement immédiat ; sinon nouvel essai dans 1 h | Erreur : « fournir un nouveau jeton » |
| 401 à l'enrôlement | Jeton expiré, révoqué ou épuisé : gardé dans la configuration, nouvel essai dans 1 h | Erreur : « en fournir un nouveau » |

### 3.3 Suivi, révocation, mise à jour

- **Suivi** ([CFG-62](https://github.com/tafarina-project/tafarina/blob/main/docs/reference/processus/gestion-de-la-configuration.md#5-règles-de-gestion)) : l'onglet « Agents d'inventaire » liste les agents des périmètres gérés avec leur actif du sas ; la console relance un agent **silencieux depuis plus de 30 jours** ou d'une **version antérieure à celle de l'API**.
- **Révocation** : par le gestionnaire, agent par agent ; le rapport suivant reçoit 401 et l'agent efface son identité. Un jeton révoqué n'enrôle plus, sans toucher aux agents déjà enrôlés.
- **Mise à jour** : pas de mise à jour automatique (ADR-0034) ; l'organisation déploie le nouveau binaire par ses outils (GPO, Intune, gestionnaire de paquets, script) : remplacer le fichier, puis redémarrer le service. L'identité et la configuration sont gardées ; relancer le script d'installation demande un nouveau jeton et réenrôle le poste.

## 4. Données collectées

| Champ du rapport | Windows | Linux |
|---|---|---|
| `hostname`, `fqdn`, `domain` | Nom de l'ordinateur, résolution DNS, suffixe du domaine | `hostname`, résolution DNS |
| `operatingSystem`, `osVersion` | `ProductName` du registre (« Windows 11 » à partir du build 22000), `DisplayVersion` (24H2…) | `PRETTY_NAME` d'`/etc/os-release` |
| `kind` | `ProductType` (poste de travail ou serveur), sinon le type de châssis | Type de châssis DMI (bureau, portable… → poste de travail ; serveur, lame, baie → serveur) |
| `manufacturer`, `model`, `serialNumber` | Table SMBIOS du micrologiciel (`GetSystemFirmwareTable`), sans WMI | `/sys/class/dmi/id` (`sys_vendor`, `product_name`, `product_serial` rendu lisible au groupe de l'agent par l'installation) |
| `interfaces` | Interfaces actives hors boucle locale : nom, MAC, adresses (16 au plus, 64 interfaces au plus) | idem |
| `software` | Clés « Uninstall » de HKLM (64 et 32 bits), hors composants système et mises à jour ; 5 000 au plus | Paquets dpkg, sinon rpm, sinon apk ; 5 000 au plus |
| `services` | Services démarrés ; 300 au plus | Unités systemd `.service` en cours ; 300 au plus |
| `agentVersion` | Version de l'agent, comparée à celle de l'API (CFG-62) | idem |

**Jamais collecté** : compte connecté ou dernier utilisateur, profils et clés de registre
d'utilisateur (HKCU), fichiers, historique de navigation, processus, contenu des disques.
Sous Linux, l'unité systemd interdit au service l'accès aux répertoires personnels
(`ProtectHome=true`). `tafarina-agent inventory` affiche le rapport exact qui serait envoyé,
sans rien envoyer : l'organisation vérifie elle-même ce qui part.

## 5. Sécurité

| Sujet | Mesure |
|---|---|
| Transport | **HTTPS seulement** : une adresse `http://` est refusée au démarrage, sans rien envoyer. Certificat validé par le magasin du système ; ou, si `caFile` est donné, par cette seule autorité : la chaîne se construit sur elle, à travers les autorités intermédiaires que le serveur présente avec son certificat, et le certificat doit porter l'usage « authentification serveur », comme l'exige le système ; un nom de serveur qui ne correspond pas est toujours refusé. Le certificat autosigné du serveur peut être fourni lui-même comme autorité. Le nom se lit dans les noms alternatifs du certificat (SAN), comme dans les navigateurs : un nom porté par le seul « CN » ne suffit pas. TLS 1.2 et 1.3. Pas de redirection suivie |
| Exposition | L'agent n'ouvre aucun port. Les routes `/api/agent/…` ne s'exposent pas hors du réseau de l'organisation (décision du 2026-12-05, [exploitation](https://github.com/tafarina-project/tafarina/blob/main/docs/reference/exploitation.md)) |
| Jeton d'enrôlement (`sae_…`) | Écrit dans `agent.json` par l'installation, **effacé du fichier** dès l'enrôlement réussi ; côté Tafarina, gardé haché, à durée et usages limités, révocable |
| Identité d'agent (`saa_…`) | Windows : chiffrée par **DPAPI à la portée de la machine**, dans `%ProgramData%\Tafarina\Agent` dont l'héritage est coupé (Administrateurs, SYSTEM, LocalService) ; Linux : `/var/lib/tafarina-agent/identity.json`, **créé en 0600** dans un dossier 0700 du compte de l'agent. Elle ne sert qu'à déposer les rapports de ce poste |
| Compte du service | Windows : `LocalService` ; Linux : compte système `tafarina-agent` sans shell ni répertoire personnel, sans capacité, système de fichiers en lecture seule sauf sa configuration et son identité (`ProtectSystem=strict`), familles d'adresses restreintes |
| Journal | Jamais le jeton ni le secret (l'identité s'écrit « agent 42 ») ; motifs d'échec sans contenu de requête ; journald sous Linux, journal des événements (Application, source `tafarina-agent`) sous Windows, rapports déposés compris |
| Code | Pas de mise à jour automatique ni de signature fournie : binaires publiés avec leurs sommes SHA-256 et une attestation de provenance de la CI ([CFG-64](https://github.com/tafarina-project/tafarina/blob/main/docs/reference/processus/gestion-de-la-configuration.md#5-règles-de-gestion)) ; l'organisation signe si elle le souhaite |

## 6. Installation et commandes

**Prérequis** : un jeton d'enrôlement (Configuration › Découverte › Agents d'inventaire,
gestionnaire du périmètre) et l'adresse HTTPS de Tafarina joignable depuis le poste.

> **Disponibilité** : la **v1.4.1** est la première version en Rust, pour Tafarina 1.4.0. Elle remplace la
> v1.4.0 (2026-12-28), dont l'installateur Windows ne crée pas le service. Les archives de l'ancien nom
> (`saloha-agent`, 1.2.0 et 1.3.0) restent jointes aux versions correspondantes du produit. Côté serveur,
> les routes `/api/agent/…` existent depuis la v1.2.0 : une installation plus ancienne se met à jour d'abord.

**Télécharger et vérifier** ([CFG-64](https://github.com/tafarina-project/tafarina/blob/main/docs/reference/processus/gestion-de-la-configuration.md#5-règles-de-gestion)) :
chaque [version](https://github.com/tafarina-project/tafarina-agents/releases) de ce dépôt porte
`tafarina-agent-<version>-linux-x64.tar.gz` (binaire, `install.sh`, unité systemd, règle
tmpfiles), `tafarina-agent-<version>-win-x64.zip` (`tafarina-agent.exe`, `install.ps1`), chacun
avec la licence et un README, et `SHA256SUMS`. Prendre la dernière version de l'agent, égale
ou supérieure à celle de Tafarina : la console signale un agent plus ancien (CFG-62).

```bash
sha256sum -c SHA256SUMS --ignore-missing
gh attestation verify tafarina-agent-X.Y.Z-linux-x64.tar.gz --repo tafarina-project/tafarina-agents
```

L'attestation de provenance prouve que l'archive sort de ce dépôt, du workflow
`ci.yml` et du commit de la release ; l'organisation la vérifie avec la CLI GitHub
(`gh attestation verify`) avant de déployer. Aucune signature de code n'est fournie : une organisation qui en veut une signe le binaire avec
son propre certificat avant de déployer.

**Linux x64** (root, dans le dossier extrait de l'archive) :

```bash
sudo ./install.sh --server https://tafarina.exemple.org --token sae_… [--ca /chemin/autorite.pem]
journalctl -u tafarina-agent -f
```

Le script crée le compte `tafarina-agent`, installe le binaire dans `/opt/tafarina-agent`, écrit
`/etc/tafarina-agent/agent.json` (0600, au compte de l'agent), installe la règle tmpfiles du
numéro de série et l'unité systemd, puis démarre le service.

**Windows x64** (PowerShell en administrateur, dans le dossier extrait de l'archive) :

```powershell
.\install.ps1 -Server https://tafarina.exemple.org -Token sae_... [-CaFile C:\chemin\autorite.pem]
```

Le script copie le binaire dans `%ProgramFiles%\Tafarina\Agent`, écrit la configuration dans
`%ProgramData%\Tafarina\Agent` (ACL restreinte), crée la source du journal des événements et
le service `TafarinaAgent` (démarrage automatique différé, `LocalService`, redémarrage sur
échec), puis le démarre.

**Mise à jour d'un agent installé sous l'ancien nom** (`saloha-agent`, service `SAlohaAgent`,
[ADR-0033](https://github.com/tafarina-project/tafarina/blob/main/docs/decisions/adr-0033-s-aloha-devient-tafarina.md)) : lancer l'installateur de la
nouvelle archive **sans option**, `sudo ./install.sh` ou `.\install.ps1`. Il arrête l'ancien
service, reprend l'adresse du serveur, l'autorité et l'identité de l'agent, démarre le nouveau
service, puis retire l'ancienne installation. Le poste n'est pas réenrôlé et garde son agent
dans la console. Sous Windows, l'identité est chiffrée par la machine : l'agent la relit telle
qu'elle a été écrite, puis la réécrit. Lancé avec `--server` et `--token`, l'installateur écrit
une configuration neuve et reprend tout de même l'identité. Les variables
`SALOHA_AGENT_CONFIG` et `SALOHA_AGENT_IDENTITY` restent lues quand les nouvelles sont absentes.

**Configuration** (`agent.json`) :

```json
{
  "server": "https://tafarina.exemple.org",
  "enrollmentToken": "sae_…",
  "caFile": "/etc/tafarina-agent/ca.pem"
}
```

| Emplacement | Windows | Linux |
|---|---|---|
| Binaire | `%ProgramFiles%\Tafarina\Agent\tafarina-agent.exe` | `/opt/tafarina-agent/tafarina-agent` |
| Configuration | `%ProgramData%\Tafarina\Agent\agent.json` | `/etc/tafarina-agent/agent.json` |
| Identité | `%ProgramData%\Tafarina\Agent\identity.dat` (DPAPI) | `/var/lib/tafarina-agent/identity.json` (0600) |
| Journal | Observateur d'événements › Application › `tafarina-agent` | `journalctl -u tafarina-agent` |

`TAFARINA_AGENT_CONFIG` et `TAFARINA_AGENT_IDENTITY`, ou `--config` et `--identity`, remplacent
ces emplacements.

| Commande | Effet |
|---|---|
| `tafarina-agent run` | Le service (commande des scripts d'installation) |
| `tafarina-agent once` | Un cycle, enrôlement compris, puis s'arrête : code 0 si le rapport est déposé ; pour vérifier une installation |
| `tafarina-agent inventory` | Affiche le rapport qui serait envoyé, sans rien envoyer |
| `tafarina-agent version` | Version de l'agent |

**Désinstaller** : Linux — `systemctl disable --now tafarina-agent`, puis supprimer
`/opt/tafarina-agent`, `/etc/tafarina-agent`, `/var/lib/tafarina-agent`, l'unité et
`/etc/tmpfiles.d/tafarina-agent.conf` ; Windows — `sc.exe stop TafarinaAgent`,
`sc.exe delete TafarinaAgent`, puis supprimer les deux dossiers. Révoquer ensuite l'agent dans
Tafarina.

## 7. Dépannage

| Symptôme (journal) | Cause probable | Que faire |
|---|---|---|
| « L'agent ne parle qu'en HTTPS » | `server` en `http://` | Donner l'adresse HTTPS de Tafarina |
| « certificat du serveur refusé » | Autorité interne inconnue du système, ou nom qui ne correspond pas | Fournir l'autorité racine (`--ca`, `-CaFile`) ; vérifier que l'adresse porte le nom du certificat et que le serveur présente ses autorités intermédiaires |
| « Jeton d'enrôlement refusé » | Jeton expiré, révoqué ou épuisé | Créer un jeton et le mettre dans `enrollmentToken` |
| « Ni identité d'agent ni jeton » | Identité effacée (révoquée) sans nouveau jeton | Ajouter un jeton à la configuration |
| « Identité d'agent refusée » | Agent révoqué, ou poste réenrôlé ailleurs | Nouveau jeton si le poste doit rester inventorié |
| « trop tôt selon Tafarina » | Deux rapports à moins de 30 minutes (redémarrages répétés) | Rien : l'agent attend le délai indiqué |
| Numéro de série absent (Linux) | Règle tmpfiles non appliquée | `systemd-tmpfiles --create /etc/tmpfiles.d/tafarina-agent.conf` |
| « nom du serveur introuvable » (Linux) | Nom connu d'un seul module de résolution du poste (mDNS, annuaire) : l'agent lit `/etc/hosts` et les serveurs de `/etc/resolv.conf` | Porter le nom au DNS de l'organisation, ou dans `/etc/hosts` |
| Agent « silencieux » dans la console | Poste hors du réseau de l'organisation depuis plus de 30 jours, ou service arrêté | Vérifier le service et le VPN ; `tafarina-agent once` pour un essai |

## 8. Construction et tests

```bash
bash scripts/publier-agent.sh vX.Y.Z publication     # les deux archives et SHA256SUMS
cd agent
cargo test                                           # tests, sans réseau
cargo run -- inventory                               # le rapport de ce poste, sans rien envoyer
```

La version de Rust est celle de `agent/rust-toolchain.toml`, installée par `rustup`. Les archives
se construisent toutes deux sous Linux, avec `musl-tools` et `gcc-mingw-w64-x86-64`. Chaque binaire
pèse environ 3 Mo, 1,5 Mo en archive. La version vient de `TAFARINA_AGENT_VERSION`, que le script
pose (celle de la release, comme les images).

**Distribution** ([CFG-64](https://github.com/tafarina-project/tafarina/blob/main/docs/reference/processus/gestion-de-la-configuration.md#5-règles-de-gestion)) :
le workflow [`ci.yml`](https://github.com/tafarina-project/tafarina-agents/blob/main/.github/workflows/ci.yml) se déclenche quand le mainteneur
**publie une release** : `scripts/publier-agent.sh` construit les deux archives et
`SHA256SUMS`, `actions/attest-build-provenance` atteste les archives, puis elles sont
jointes à la release. Le workflow ne crée ni ne publie aucune release lui-même. Sur chaque pull
request et sur `main`, les tests, la même construction et l'essai des installateurs tournent, sans rien
publier.

| Tests | Ce qu'ils prouvent |
|---|---|
| `cargo test`, sous Linux et sous Windows (sans réseau ni base, dans la CI) | Calendrier (aléa, délai croissant, 429, veille du poste) ; configuration (HTTPS seulement, jeton effacé, droits du fichier gardés, fichier écrit par PowerShell) ; identité en 0600 ou chiffrée par DPAPI, relue sous l'ancienne entropie, secret jamais affiché ; lecture d'os-release, des paquets, des services, de la table SMBIOS, des noms Windows ; contrat exact du rapport, sans champ d'utilisateur |
| `tests/cycle.rs`, `tests/certificat.rs` | Contre un vrai serveur HTTPS sur la boucle locale : cycle complet (enrôlement, rapport, 401, 413, 400, 429, 302, réseau absent), sans jeton ni secret au journal ; certificat validé par l'autorité fournie, y compris à travers une autorité intermédiaire présentée par le serveur, jamais pour un autre nom, ni périmé, ni sans l'usage « authentification serveur » |
| `scripts/essai-installation.sh` et `.ps1` (dans la CI, sur Ubuntu et Windows Server) | L'archive installée par son installateur : service démarré sous son compte, enrôlement et rapport reçus, jeton effacé, identité protégée, rapport au journal, arrêt propre ; puis reprise d'un agent installé sous l'ancien nom, sans réenrôlement |
| Essai de version, à la main, contre les images publiées de Tafarina | Le cycle de l'archive Linux contre la vraie API, en HTTPS derrière une autorité interne à intermédiaire : enrôlement, rapport déposé, poste au sas (source « Agent »), jeton effacé de la configuration, identité en 0600, agent non signalé comme ancien. Fait le 2026-12-28 pour la v1.4.0 et le 2026-12-29 pour l'agent en Rust, qui a aussi remplacé un agent 1.4.0 en gardant son identité, sur Ubuntu 26.04. **Non éprouvés** : un poste Windows 10 ou 11, la relance du service après un échec |

## 9. Hors de cette version

- macOS et ARM (ADR-0034 : Windows x64 et Linux x64 d'abord) ; paquets `.deb`, `.rpm` ou MSI.
- Toute exposition hors du réseau de l'organisation (écartée par la décision du 2026-12-05).
