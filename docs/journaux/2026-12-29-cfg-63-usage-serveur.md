# 2026-12-29 — CFG-63 : l'autorité fournie n'accepte qu'un certificat d'authentification serveur

<sub>[← Documentation de l'agent](../agent-d-inventaire.md)</sub>

## Usage du certificat vérifié avec l'autorité fournie

- **Quoi** : quand l'installation fournit l'autorité de l'organisation (`caFile`), la chaîne refaite sur elle exige l'usage étendu « authentification serveur » (1.3.6.1.5.5.7.3.1), comme la validation du système et comme la connexion LDAPS du produit. Un certificat que cette autorité a émis au même nom pour un autre usage (authentification client seule) est refusé, directement sous la racine comme à travers une autorité intermédiaire.
- **Pourquoi** : la validation par l'autorité fournie remplace celle du système ; elle n'en garde pas moins toutes les exigences.
- **Fichiers** : `agent/Tafarina.Agent/AgentApi.cs` (`TrustedBy`), `tests/Tafarina.Agent.Tests/RunnerTests.cs`, `docs/agent-d-inventaire.md` (§ 5 et § Tests).
- **Preuve** : test `CFG_63_l_autorite_fournie_n_accepte_qu_un_certificat_d_authentification_serveur` — rouge avant la correction (certificat client accepté), vert après ; certificats serveur acceptés avec et sans autorité intermédiaire.
- **Limite** : un certificat sans aucun usage étendu reste accepté, comme par le système.
- **Documentation** : [`agent-d-inventaire.md`](../agent-d-inventaire.md).
