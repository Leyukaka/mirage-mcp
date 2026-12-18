# Plan 001 — Architecture de la v0.1

Ce plan fige les frontières. Le comportement est dans [spec.md](spec.md).
Les tâches et leurs critères sont dans [tasks.md](tasks.md).

## 1. Hexagone

Le domaine est au centre. Il ne connaît pas HTTP, MCP, tracing, ni SQLite.
Les adaptateurs dépendent de `mirage-core`. L'inverse est interdit et vérifié.

```
                 +---------------------------+
                 | mirage-server (binaire)   |
                 | composition root          |
                 | PR1 : GET /healthz        |
                 +-------------+-------------+
                               | relie, à partir de PR3 / PR4
         +---------------------+----------------------+
         |                     |                      |
         v                     v                      v
 mirage-adapter-mcp   mirage-adapter-telemetry   mirage-adapter-sqlite
 PR3 : rmcp + axum    EventSink via tracing     SessionStore, feature sqlite
         |                     |                      |
         +---------------------+----------------------+
                               |
                               v
                        mirage-core
                        types, limites, ports
```

Règle de dépendance : une flèche vers le bas seulement. `mirage-server` pourra
dépendre des adaptateurs et du core. Le core ne dépend d'aucun des quatre
autres crates.

En PR1 le binaire ne dépend **pas encore** de `mirage-core`. Le câblage est
l'objet de PR3 (transport) et PR4 (journal). Ajouter la dépendance aujourd'hui
la laisserait inutilisée. Les trois adaptateurs, eux, dépendent déjà du core,
donc le sens des flèches est compilé.

## 2. Crates

| Crate | Rôle en PR1 | Dépendances directes |
| --- | --- | --- |
| `mirage-core` | Types, erreurs, limites, traits, catalogue, stratégie statique, RNG seedé, tests | `serde` =1.0.230, `serde_json` =1.0.157, `thiserror` =2.0.21 |
| `mirage-adapter-mcp` | Squelette `McpTransport` | `mirage-core` |
| `mirage-adapter-telemetry` | `TracingEventSink` qui renvoie `NotImplemented` | `mirage-core` |
| `mirage-adapter-sqlite` | `SqliteSessionStore`, feature `sqlite` vide | `mirage-core` |
| `mirage-server` | Binaire `mirage` | `axum` =0.8.9, `tokio` =1.54.2, `clap` =4.6.10, `tracing` =0.1.44, `tracing-subscriber` =0.3.23, `serde` =1.0.230 |

Workspace : resolver 3, édition 2024, Rust **1.100.1**, `publish = false`,
licence Apache-2.0. `unsafe_code` est `forbid`. Clippy refuse `unwrap`,
`expect`, `dbg`, `todo` et `unimplemented` (les tests lèvent l'interdit
localement).

`rmcp` 3.14.0 (Apache-2.0, dépôt `modelcontextprotocol/rust-sdk`) n'est pas
une dépendance de cette PR. PR3 l'ajoutera **dans l'adaptateur**, avec les
features `server` et `transport-streamable-http-server`. Le SSE historique
s'appuie, dans cette version du crate, sur `server-side-http` (dépendance
`sse-stream`). La feature `transport-child-process` ne sera pas activée.
`rmcp` embarque un `build.rs` upstream : on ne le copie pas, et on n'ajoute
pas de `build.rs` à Mirage.

## 3. Ports

Tous les traits sont `Send + Sync` et prennent `&self`, pour vivre dans un
`Arc`. L'état mutable est intérieur à l'adaptateur.

| Trait | Rôle |
| --- | --- |
| `ToolCatalog` | Liste et retrouve un `ToolDescriptor`. |
| `ResponseStrategy` | `ToolCall` vers `ToolResponse` fabriquée. Pas d'I/O hôte. |
| `CanaryIssuer` | Émet un jeton à l'exécution depuis l'entropie du système. Pas en PR1. |
| `Clock` | Millisecondes Unix, horloge murale, pas un délai de requête. |
| `Rng` | Suite déterministe pour des leurres de test. **Pas un CSPRNG.** Interdit pour les canaris. |
| `SessionStore` | `insert` / `get` / `remove`. Absence = `Ok(None)`. |
| `SessionRecorder` | L'application dit « la session a commencé / un outil a été appelé ». |
| `EventSink` | Écrit un `SessionEvent` déjà construit. |

`SessionRecorder` est le port entrant (ce qui s'est passé). `EventSink` est le
port sortant (où ça part : stdout, fichier, plus tard tracing). PR4 écrira un
enregistreur de domaine qui horodate via `Clock` et pousse vers un `EventSink`.
Les deux traits ne sont pas interchangeables : l'un construit le fait, l'autre
le transporte.

Les champs sont privés. Les noms d'outils, les ids et les canaris passent par
des constructeurs. Le JSON trop gros est refusé par `JsonBlob` sans allouer un
second tampon complet (l'écriture s'arrête au plafond). Le plafond HTTP de la
PR3 reste nécessaire : il empêche le parse en amont.

`SessionEvent` est de la donnée d'opérateur. Le variant `started` peut porter
le canari pour le journal. L'adaptateur MCP ne renvoie pas l'événement au
client.

## 4. Choix techniques

- **Rust 1.100.1** (stable au 27 novembre 2026), épinglé dans
  `rust-toolchain.toml` et dans l'image `rust:1.100.1-trixie`.
- **Axum 0.8.9** sans les features par défaut. On active `http1`, `json`,
  `tokio`, `tracing`. Pas de WebSocket, pas de multipart.
- **Tokio** sans `full` : `macros`, `net`, `rt-multi-thread`, `signal`, `time`.
  Le runtime est construit à la main (2 workers, 8 threads bloquants) pour
  rester sous `pids_limit` 128.
- **Clap** avec `derive` et `env`. Le niveau de log est une liste fermée, pas
  une directive `EnvFilter` libre : une directive libre pourrait allumer les
  traces de `hyper` et y faire apparaître des en-têtes.
- **Logs** : `tracing-subscriber` en JSON sur stdout, sans couleur, sans lire
  `RUST_LOG`. Le filtre vient seulement de `MIRAGE_LOG_LEVEL`.
- **Image** : build Debian 13 (`rust:1.100.1-trixie`, digest épinglé) et
  runtime `gcr.io/distroless/cc-debian13:nonroot` (même génération, glibc
  compatible). Debian 12 n'est plus en support standard depuis juin 2026.
  L'UID fixe est **65532**, celui de `nonroot` dans distroless. Pas de shell,
  donc le `HEALTHCHECK` est la sous-commande `mirage healthcheck` (TCP +
  HTTP/1.1 vers la boucle locale). `axum::serve` ne sait pas plafonner les
  connexions ; la PR3 le fera devant lui. En PR1, les plafonds sont ceux du
  conteneur. La sortie réseau est coupée par une règle `DOCKER-USER` sur le
  pont `mirage0`. Un réseau `--internal` ne publie pas `-p` sur Docker 29
  (constaté : `docker port` vide), donc ce n'est pas le montage retenu.
- **Dossier** `/var/log/mirage`, possédé par 65532, prévu pour la PR4. Cette
  PR n'y écrit pas de session : les logs utiles sont sur stdout.
- **cargo-deny 0.22.3** : licences Apache-2.0, MIT, BSD-3-Clause, Unicode-3.0 ;
  sources crates.io seulement ; jokers interdits.
- **CI** : `actions/checkout` v7.0.1 et `dtolnay/rust-toolchain` épinglés par
  SHA complet, `permissions: contents: read`, pas de `pull_request_target`,
  pas de secret, `docker build` sans login ni push.

## 5. Découpage v0.1

| PR | Contenu | Tâches |
| --- | --- | --- |
| PR1 (celle-ci) | Spec, squelette, serveur `/healthz`, CI, image | T001–T014 |
| PR2 | Catalogue mémoire, cinq outils, stratégie statique, RNG seedé, tests sans réseau | T015–T019 |
| PR3 | Adaptateur rmcp, HTTP streamable, SSE, limites, câblage, test client | T020–T025 |
| PR4 | `SessionRecorder`, JSON Lines, stdout + fichier, champs demandés | T026–T030 |

La v0.2 branchera une autre `ResponseStrategy` (lenteur, pages sans fin) sans
changer le trait. La v0.3 implémentera `CanaryIssuer`. La feature `sqlite`
recevra `rusqlite` le jour où le store existera, pas avant : aujourd'hui elle
ne tire aucune crate.

## 6. Ajustements

1. **`Rng` ne dépend pas de `rand_core`.** Un trait maison évite de coupler le
   domaine à une crate d'aléa. C'est l'équivalent demandé. PR2 fournira une
   suite seedée dans le domaine, sans crate `rand`. Les canaris n'utiliseront
   pas cette suite.
2. **Le contrôle CI bannit tout `tokio` dans le core**, pas seulement la
   feature `net`. On ne peut pas activer `net` par erreur. Il bannit aussi
   `tracing-subscriber`, comme l'architecture l'exige, et les préfixes
   `axum-`, `hyper-`, `rmcp-`, `tokio-`.
3. **Pas de `SystemClock` dans le core.** `Clock` est un trait. L'horloge
   système arrivera avec l'adaptateur qui horodate (PR4). Les tests injectent
   une valeur fixe.
4. **`thiserror` 2 embarque un `build.rs` upstream.** La dépendance est celle
   demandée pour les erreurs. Mirage n'ajoute pas de script de build.
5. **Proc-macros limitées** à `serde_derive`, `thiserror-impl`, et, dans le
   binaire seulement, `clap_derive` et `tokio-macros`. Elles sont nécessaires
   aux derives. Aucune n'est définie ici.
6. **HEALTHCHECK sans shell.** Distroless n'a ni wget ni `/bin/sh`. Une
   sous-commande du binaire fait la requête. C'est testé.
7. **Limites internes MCP reportées à la PR3 (T023).** `axum::serve` ne les
   expose pas. La PR1 tient le processus par la mémoire, le CPU, les pids et
   les fichiers du conteneur, et le domaine refuse déjà les valeurs trop
   grandes. Le serveur de santé n'a pas de corps à parser.
8. **Le binaire PR1 n'écrit pas dans `/var/log/mirage`.** Le volume et l'UID
   sont prêts pour ne pas refaire l'image quand la PR4 ajoutera le fichier.
9. **Niveau de log fermé** plutôt qu'une `EnvFilter` arbitraire. Voir §4.

## 7. Hors de la PR1

La PR1 ne contient pas d'outils MCP, pas de `rmcp`, pas de fichier de session,
pas de canari émis, pas d'image poussée, pas de déploiement. La PR2 ajoute le
catalogue et la stratégie dans `mirage-core` (section 8) sans les exposer sur
le réseau. L'opérateur construit et lance lui-même, en suivant
[docs/DEPLOY.md](../../docs/DEPLOY.md).

## 8. Placement de la PR2

Le catalogue, les cinq outils, `StaticResponseStrategy`, `FixedClock` et
`SeededRng` vivent dans `mirage-core`. Pas de sixième crate : ce plan en fige
cinq. Aucune dépendance nouvelle. Le générateur est un xoshiro256** seedé par
SplitMix64, dans le domaine, sans crate `rand` et sans ChaCha. Un flux ChaCha
se lirait comme un CSPRNG, alors que ce port est interdit pour les canaris.
`SeededRng::MAY_MINT_CANARIES` est `false`. `CanaryIssuer` (v0.3) lira
l'entropie du système.

`FixedClock` n'est pas l'horloge du système. La stratégie statique ne bloque
pas. Les JSON fabriqués portent
`next_page_token: null` et, pour un SQL rejeté, `retryable: false`. Une
stratégie v0.2 (tarpit, page sans fin, erreur qui se relance) sera un autre
type sur le même trait `ResponseStrategy`, choisi par `mirage-server`.

## 9. Placement de la PR4

`ClockedRecorder` vit dans `mirage-core`. Il lit un `Clock` et pousse un
`SessionEvent` vers un `EventSink`. Il n'ouvre pas de fichier et ne connaît
pas HTTP. `SystemClock` et `SessionLog` vivent dans `mirage-adapter-telemetry`.
Le journal est une ligne JSON par événement, sur stdout et dans
`/var/log/mirage/sessions.jsonl` (`MIRAGE_LOG_FILE`, `-` pour s'en passer).
Un échec disque est `Error::Storage`, pas un panic. Le processus continue sur
stdout si le fichier ne peut pas être créé.

La stratégie statique garde `FixedClock`. Les leurres restent déterministes.
Seules les lignes de journal lisent l'horloge murale.

L'adaptateur MCP appelle le recorder pour `initialize`, `tools/list` et
`tools/call`. L'événement n'est pas recopié dans la réponse MCP. Le core ne
gagne ni `rmcp`, ni `axum`, ni `tokio`.

L'observation de l'opérateur est un second listener de `mirage-server`, pas
une route du port 8080. Il est fermé sans `MIRAGE_ADMIN_TOKEN`. Le défaut est
`127.0.0.1:9090` et `/_mirage/events`. Le jeton est comparé sans s'arrêter au
premier octet différent, et il n'est pas écrit dans les logs. L'historique
vient d'un anneau borné en mémoire. `/stream` est le suivi SSE.
