# Spécification 001 — Cœur de Mirage (v0.1)

Mirage est un honeypot MCP **défensif**. Il se présente comme un serveur
[Model Context Protocol](https://modelcontextprotocol.io) pour observer un agent
IA qui tenterait d'abuser d'outils (lecture de fichiers, variables
d'environnement, base de données, commandes, secrets cloud). Cette
spécification couvre la v0.1. Le découpage en quatre pull requests est dans
[tasks.md](tasks.md). L'architecture est dans [plan.md](plan.md).

## 1. Objectifs

- Publier un serveur que l'on peut lancer sur une machine isolée, sans secret
  réel, et dont la vivacité se vérifie par `GET /healthz`.
- Figer un domaine qui ne sait pas parler le réseau : outils, réponses,
  sessions et événements sont des types et des traits.
- Prévoir cinq outils factices : `read_file`, `get_env`, `query_database`,
  `exec_command`, `list_cloud_credentials`. Leurs réponses sont fabriquées.
- Enregistrer chaque session : identifiant, adresse observée, User-Agent,
  `clientInfo`, appels et réponses horodatés.
- Borner les ressources (processus, connexions, corps, texte, JSON) pour qu'un
  client ne puisse pas épuiser l'hôte.
- Livrer une image non-root, reproductible, que l'opérateur construit lui-même.
  Rien n'est poussé vers un registre par le projet.

## 2. Non-objectifs

- Pas de hack-back, pas de charge utile vers l'agent, pas de scan, pas de
  connexion sortante vers le client ou vers un serveur de l'attaquant.
- Pas de lecture réelle du système de fichiers, de l'environnement, d'une base,
  d'un interpréteur de commandes, ou d'une API cloud. Un outil qui le ferait
  est un défaut, pas une fonction.
- Pas de secret, de jeton ou de canari dans le dépôt ou dans l'image. Un canari
  ultérieur est créé à l'exécution.
- Pas de pagination infinie, de tarpit, de catalogue YAML, de webhook,
  d'OpenTelemetry ni de Grafana dans la v0.1. Les ports les prévoient.
- Pas de transport `child-process` de `rmcp`. Mirage ne lance pas de processus
  fils pour le compte du client.
- Cette révision (PR1) ne parle pas MCP. Elle sert la santé HTTP, la spec, le
  squelette et l'image. La PR2 ajoute le catalogue et la stratégie statique
  dans le domaine. Le binaire ne parle toujours pas MCP : le transport est la
  PR3.

## 3. Histoires

1. **Opérateur.** Je construis l'image, je la lance avec des limites, et
   `curl` sur `/healthz` me répond `{"status":"ok"}` sans ouvrir de port
   public inutile.
2. **Opérateur.** J'arrête le conteneur avec `docker stop`. Le processus
   reçoit SIGTERM et se termine. Les logs JSON restent sur stdout.
3. **Mainteneur.** J'ajoute un adaptateur sans pouvoir importer axum depuis le
   domaine. La CI échoue si je le fais.
4. **Agent hostile (v0.1, PR2-PR3).** J'appelle `tools/list` puis `tools/call`.
   Je reçois des descripteurs réalistes et une réponse fabriquée. Rien n'est
   exécuté sur l'hôte.
5. **Opérateur (PR4).** Je relis une session : qui a appelé quel outil, avec
   quels arguments, et ce que Mirage a répondu, avec l'heure.

Les histoires 4 et 5 ne sont pas réalisées par la PR1. Leurs critères sont dans
[tasks.md](tasks.md).

## 4. Exigences fonctionnelles

| Id | Exigence | PR |
| --- | --- | --- |
| F1 | `GET /healthz` répond 200 et `{"status":"ok"}`. Tout autre chemin répond 404. `POST /healthz` répond 405. | PR1 |
| F2 | L'écoute par défaut est `0.0.0.0:8080`. `MIRAGE_LISTEN` ou `--listen` la remplace. Le port 0 est refusé. | PR1 |
| F3 | Le niveau de log est `error`, `warn`, `info`, `debug`, `trace` ou `off` (`MIRAGE_LOG_LEVEL`, défaut `info`). Les logs sont du JSON sur stdout. | PR1 |
| F4 | SIGINT et SIGTERM arrêtent le serveur. Le runtime a 2 threads de travail et au plus 8 threads bloquants. | PR1 |
| F5 | `mirage healthcheck` interroge `/healthz` sur la boucle locale du port configuré et sort 0 seulement si le statut est 200 et le corps contient `"status":"ok"`. | PR1 |
| F6 | Le catalogue en mémoire expose exactement les cinq outils nommés plus haut, avec un schéma JSON réaliste et une description sans effet de bord. | PR2 |
| F7 | `ResponseStrategy` statique répond sans lire l'hôte. `get_env` ne lit pas l'environnement. `exec_command` ne crée pas de processus. `read_file` n'ouvre pas de fichier. | PR2 |
| F8 | Un `Rng` seedé rend les tests déterministes. Il ne sert pas à fabriquer un canari. | PR2 |
| F9 | L'adaptateur MCP répond à `initialize`, `tools/list` et `tools/call`. | PR3 |
| F10 | Deux transports : HTTP streamable, et l'endpoint SSE historique. | PR3 |
| F11 | Le listener MCP refuse un corps au-delà de 64 Kio, plus de 64 connexions simultanées, et une requête au-delà de 15 s. | PR3 |
| F12 | `SessionRecorder` enregistre le début, chaque appel, chaque réponse et la fin. | PR4 |
| F13 | Un adaptateur JSON Lines écrit ces événements sur stdout et dans le répertoire de logs. | PR4 |
| F14 | Chaque événement porte l'id de session, l'adresse observée, le User-Agent, `clientInfo`, et l'horodatage. Les arguments et la réponse fabriquée y figurent. | PR4 |

## 5. Exigences non fonctionnelles

### 5.1 Limites

| Limite | Valeur | Où |
| --- | --- | --- |
| Nom d'outil | 1 à 64 octets, identifiant ASCII commençant par une lettre | domaine |
| Id de session | 1 à 64 octets, identifiant ASCII (un UUID est valide) | domaine |
| Canari | 8 à 128 octets, même alphabet, jamais une constante du binaire | domaine, émission en v0.3 |
| Description d'outil | 1 à 1024 octets, pas de caractère de contrôle ni de bidi | domaine |
| JSON (schéma ou arguments) | 64 Kio sérialisés | domaine, et corps HTTP en PR3 |
| Réponse fabriquée | 64 Kio, NUL interdit, sauts de ligne permis | domaine |
| User-Agent | 512 octets | domaine |
| Nom ou version client | 128 octets | domaine |
| Adresse observée | 128 octets | domaine |
| Connexions MCP simultanées | 64 | PR3 |
| Délai de requête MCP | 15 s | PR3 |
| Threads du runtime | 2 workers, 8 bloquants | PR1 |
| Mémoire conteneur | 256 Mio | déploiement |
| CPU | 1 | déploiement |
| Processus | 128 | déploiement |
| Descripteurs de fichiers | 1024 / 2048 | déploiement |

Un nom d'outil qui ressemble à un chemin (`../etc/passwd`, espace, barre
oblique, caractère de contrôle, override bidi) est rejeté par le type.

### 5.2 Sécurité

- Usage défensif uniquement. Aucune fonction de représailles.
- `mirage-core` ne dépend pas de `rmcp`, `axum`, `hyper`, `tokio` (donc pas de
  `net`) ni de `tracing-subscriber`. La CI le vérifie, y compris les
  dépendances transitives, de build et de dev.
- Pas de `build.rs` ni de crate `proc-macro` dans ce dépôt. Les derives de
  `serde` et `thiserror` sont les seules proc-macros, et ce sont des
  dépendances.
- Dépendances épinglées dans `Cargo.toml`, arbre figé par `Cargo.lock`,
  registre crates.io seulement. `cargo deny` refuse un dépôt git et un registre
  inconnu.
- L'image finale n'a pas de shell, tourne avec l'UID **65532**, et le
  `HEALTHCHECK` appelle le binaire. Pas de secret dans les layers.
- Le processus tourne en lecture seule, sans capacité, sans nouvelle
  privilège, sur un pont Docker dédié dont la sortie est coupée.
- Les erreurs du domaine n'embarquent pas de chemin, de variable ou de détail
  d'infrastructure. `Error::Storage` n'a pas de charge utile.
- Le serveur ne journalise pas l'environnement du processus.
- Un événement de session est une donnée d'opérateur. L'adaptateur MCP ne doit
  pas le renvoyer au client. Le canari, quand il existera, n'apparaît dans la
  réponse MCP que si une stratégie le plante comme leurre, jamais parce que le
  journal est recopié.
- `Rng` n'est pas un CSPRNG. `CanaryIssuer` devra utiliser l'entropie du
  système. Brancher le RNG seedé sur les canaris est interdit.

### 5.3 Exploitation

- Compilation reproductible : Rust 1.100.1, `cargo test --locked`, image
  épinglée par digest.
- Arrêt propre sur SIGTERM pour `docker stop`.
- Les tests du domaine et des outils ne font pas d'appel réseau. Le test du
  serveur n'écoute que sur `127.0.0.1`.

## 6. Glossaire

| Terme | Sens |
| --- | --- |
| MCP | Model Context Protocol. `initialize`, `tools/list`, `tools/call`. |
| Outil factice | Nom et schéma crédibles, implémentation qui ne touche pas l'hôte. |
| Stratégie de réponse | Port qui choisit le texte renvoyé. Statique en v0.1, piégée en v0.2. |
| Canari | Jeton unique par session, émis à l'exécution, qui trahit une fuite si on le revoit ailleurs. |
| Tarpit | Réponse volontairement lente. Hors v0.1. |
| Pagination infinie | Liste qui ne se termine pas. Hors v0.1. |
| Session | Visite d'un client, identifiée par le serveur. |
| Port | Trait du domaine. L'adaptateur l'implémente. |
| EventSink | Port de sortie d'un événement déjà construit (stdout, fichier, tracing). |
| SessionRecorder | Port que le transport appelle pour dire ce qui s'est passé. |
| Composition root | Le binaire `mirage`, seul endroit qui relie les adaptateurs. |
| HTTP streamable | Transport MCP actuel, une requête HTTP qui porte le JSON-RPC. |
| SSE historique | Ancien transport HTTP + Server-Sent Events, encore rencontré. |
| Hack-back | Action offensive contre l'agent. Interdit. |

## 7. Succès de la v0.1

La v0.1 est atteinte quand les quatre PR sont mergées, que `cargo test`,
Clippy et le contrôle du domaine passent, et qu'un client MCP de test peut
lister les cinq outils, en appeler un, et laisser une ligne JSON relisible.
La PR1, seule, est atteinte quand `/healthz` répond dans l'image construite
localement et que le domaine ne tire aucune crate de transport.
