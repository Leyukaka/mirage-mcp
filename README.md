# Mirage

Honeypot MCP open source, **usage défensif uniquement**. Mirage est un faux
serveur MCP qui doit piéger des agents IA attaquants : outils factices, réponses
fabriquées, et journal complet des sessions. Il ne contre-attaque pas
(*no hack-back*), n'exécute rien de ce que le client demande, et ne renvoie
aucun secret réel.

Defensive use only. This program is not an offensive tool.

Cette branche est la PR1 de la v0.1 : spécification, squelette hexagonal et
image Docker. Le binaire écoute `GET /healthz`. Le protocole MCP n'est pas
encore branché.

## Architecture

Le domaine (`crates/mirage-core`) ne dépend pas du transport. Les adaptateurs
dépendent du domaine. Le binaire `mirage` est la composition root.

```
mirage-server (binaire, aujourd'hui : /healthz)
    |
    +-- mirage-adapter-mcp          (squelette, PR3 : rmcp)
    +-- mirage-adapter-telemetry    (squelette, EventSink)
    +-- mirage-adapter-sqlite       (squelette, feature sqlite vide)
            |
            v
       mirage-core  (types, limites, ports)
```

Les ports sont des traits : `ToolCatalog`, `ResponseStrategy`, `CanaryIssuer`,
`SessionRecorder`, `EventSink`, `SessionStore`, `Clock`, `Rng`. Le détail est
dans [le plan](specs/001-mirage-core/plan.md).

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

La réponse attendue est `{"status":"ok"}`. Les logs sont du JSON sur stdout.
L'image et la variante durcie sont dans [docs/DEPLOY.md](docs/DEPLOY.md).

## Licence

[Apache License 2.0](LICENSE). Voir aussi [NOTICE](NOTICE).
