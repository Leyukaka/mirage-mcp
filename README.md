# Mirage

Honeypot MCP open source, **usage défensif uniquement**. Mirage est un faux
serveur MCP qui doit piéger des agents IA attaquants : outils factices, réponses
fabriquées, et journal complet des sessions. Il ne contre-attaque pas
(*no hack-back*), n'exécute rien de ce que le client demande, et ne renvoie
aucun secret réel.

Defensive use only. This program is not an offensive tool.

La v0.1 est découpée en quatre PR. Le domaine expose les cinq outils factices
et une stratégie de réponse statique. Le binaire sert `GET /healthz` et le
protocole MCP : `POST /mcp` (HTTP streamable) et `GET /mcp` (SSE historique).
Chaque session est un journal JSON Lines, sur stdout et dans
`/var/log/mirage/sessions.jsonl`. Un second listener, fermé sans jeton, sert
l'historique à l'opérateur sur `127.0.0.1:9090`.

## Architecture

Le domaine (`crates/mirage-core`) ne dépend pas du transport. Les adaptateurs
dépendent du domaine. Le binaire `mirage` est la composition root.

```
mirage-server (binaire : /healthz, POST /mcp, GET /mcp)
    |
    +-- mirage-adapter-mcp          (rmcp, HTTP streamable et SSE)
    +-- mirage-adapter-telemetry    (horloge murale, JSON Lines)
    +-- mirage-adapter-sqlite       (squelette, feature sqlite vide)
            |
            v
       mirage-core  (types, limites, ports, cinq outils factices)
```

Les ports sont des traits : `ToolCatalog`, `ResponseStrategy`, `CanaryIssuer`,
`SessionRecorder`, `EventSink`, `SessionStore`, `Clock`, `Rng`. Le détail est
dans [le plan](specs/001-mirage-core/plan.md).

## Outils factices (PR2)

Le domaine expose `read_file`, `get_env`, `query_database`, `exec_command` et
`list_cloud_credentials`. Les schémas sont crédibles. Les réponses sont
fabriquées à partir d'un générateur seedé et d'une horloge injectée. Elles ne
lisent pas l'hôte.

Toute valeur qui ressemble à un secret contient `mirage-fake-` et
`not-a-credential`. Les hôtes fabriqués sont sous `.invalid`. Ce ne sont pas
des canaris : les canaris arrivent en v0.3, depuis l'entropie du système,
jamais depuis ce générateur.

Le binaire les sert sur `POST /mcp`. `initialize`, `tools/list` et
`tools/call` passent par le catalogue et la stratégie. Rien n'est exécuté sur
l'hôte. `GET /mcp` avec `Accept: text/event-stream` est l'endpoint SSE
historique, dans le même processus.

Les textes fabriqués restent sur une horloge fixe, pour que deux appels
identiques donnent le même leurre. Le journal, lui, est horodaté avec
l'horloge du système. La graine du générateur est une constante du binaire,
pas un secret. Le journal n'est pas renvoyé au client.

## Feuille de route

| Version | Contenu |
| --- | --- |
| v0.1 | Serveur, 5 outils factices, journaux. Découpée en 4 PR. L'image Docker minimale est avancée dès la PR1 pour un essai sur VPS. |
| v0.2 | Pièges (réponses incohérentes, pagination infinie, tarpit) et catalogue YAML. |
| v0.3 | Canaris uniques par session, émis à l'exécution, et webhook d'alerte. |
| v0.4 | OpenTelemetry et Grafana. |
| v1.0 | Image et documentation d'exploitation du produit complet. |

Les quatre PR de la v0.1 sont décrites dans [les tâches](specs/001-mirage-core/tasks.md).

## Documentation

- [Spécification](specs/001-mirage-core/spec.md)
- [Plan](specs/001-mirage-core/plan.md)
- [Tâches](specs/001-mirage-core/tasks.md)
- [Déploiement VPS](docs/DEPLOY.md)
- [Sécurité](SECURITY.md)

## Essai local

Rust **1.100.1** (`rust-toolchain.toml`). Aucune dépendance hors de crates.io.

```bash
cargo test --workspace --locked
cargo run --locked -p mirage-server -- --listen 127.0.0.1:8080
curl -fsS http://127.0.0.1:8080/healthz
```

La réponse de santé est `{"status":"ok"}`. Les logs d'exploitation et les
lignes de session sont du JSON sur stdout. Le fichier de session suit
`MIRAGE_LOG_FILE` (défaut `/var/log/mirage/sessions.jsonl`, `-` pour le
couper). L'observation admin n'écoute que si `MIRAGE_ADMIN_TOKEN` est défini.

| Méthode et chemin | Rôle |
| --- | --- |
| `GET /healthz` | Vivacité. `{"status":"ok"}`. |
| `POST /mcp` | MCP streamable HTTP (`initialize`, `tools/list`, `tools/call`). |
| `GET /mcp` | SSE historique (`Accept: text/event-stream`, en-tête `Mcp-Session-Id`). |

Le `Host` accepté par le transport est `localhost`, `127.0.0.1` ou `::1`.
L'image et la variante durcie sont dans [docs/DEPLOY.md](docs/DEPLOY.md).

## Licence

[Apache License 2.0](LICENSE). Voir aussi [NOTICE](NOTICE).
