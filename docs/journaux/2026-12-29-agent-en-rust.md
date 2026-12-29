# 2026-12-29 — L'agent d'inventaire est réécrit en Rust

<sub>[← Documentation de l'agent](../agent-d-inventaire.md)</sub>

## Même agent, autre langage

- **Quoi** : `agent/` est un projet Rust ; le projet .NET et ses tests sont retirés. Commandes, options, variables, emplacements, format de `agent.json` et de l'identité, entropies DPAPI, noms des services, installateurs et rapport envoyé restent les mêmes : un agent installé se met à jour en remplaçant le binaire, sans réenrôler le poste.
- **Pourquoi** : décision du 2026-12-29 (ADR-0034), qui remplace l'ADR-0026 et son choix de .NET. L'agent tourne en permanence sur chaque poste : environ 8 Mo de mémoire au lieu de 70 pour un relevé, un binaire de 3 Mo au lieu de 40, sans dépendance à la distribution (Alpine comprise).
- **Preuve** : 33 tests sous Linux, 32 sous Windows, dont le cycle et la validation du certificat contre un vrai serveur HTTPS ; inventaire comparé champ à champ à celui de l'agent 1.4.0 publié, identique sur Ubuntu 26.04, Debian 11, Rocky Linux 9, Fedora et Windows Server ; installateurs éprouvés dans la CI sous Linux et Windows, installation neuve et reprise de l'ancien nom.
- **Ce qui change** :
  - sous Windows, les rapports déposés entrent au journal des événements (seuls les avertissements et les erreurs y allaient) ;
  - la configuration et l'autorité fournie sont relues à chaque cycle, sans redémarrer le service ;
  - un certificat de serveur sans nom alternatif (SAN), reconnu par son seul « CN », est refusé ;
  - sous Linux, les noms se résolvent par `/etc/hosts` et le DNS, sans les autres modules du poste (mDNS, annuaire).
- **Installateur Windows corrigé** : sous PowerShell 5.1, celui de Windows, `sc.exe create` recevait un chemin mal cité et le service n'était pas créé. `install.ps1` passe par `New-Service`, et s'enregistre avec une marque d'ordre des octets pour que ses accents se lisent. Le défaut est dans l'archive 1.4.0.
- **Essai réel** : archive Linux contre l'API publiée de Tafarina 1.4.0, en HTTPS derrière l'autorité interne de Caddy, le 2026-12-29 : enrôlement, rapport au sas, second rapport trop rapproché différé, agent révoqué dont l'identité est effacée ; un agent 1.4.0 en .NET remplacé par le binaire en Rust rapporte sous la même identité, sans réenrôlement.
- **Limite** : Windows éprouvé sur Windows Server dans la CI, pas sur un poste Windows 10 ou 11 ; la reprise sur échec du service n'est pas éprouvée.
- **Documentation** : [`agent-d-inventaire.md`](../agent-d-inventaire.md) (§ 1, 2, 5, 7 et 8), `README.md`.
