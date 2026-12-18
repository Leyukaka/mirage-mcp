# Tâches 001 — v0.1

Les exigences sont dans [spec.md](spec.md). L'architecture est dans
[plan.md](plan.md). Une tâche est faite quand tous ses critères passent.

## PR1 — Spec, squelette, Docker, CI

### T001 — `spec.md`

Rédiger `specs/001-mirage-core/spec.md` : objectifs, non-objectifs, histoires,
exigences fonctionnelles et non fonctionnelles (limites et sécurité), glossaire.

Accepté quand le fichier couvre ces sections et marque ce qui n'est pas le
travail de la PR1.

### T002 — `plan.md`

Décrire l'hexagone, les cinq crates, les ports, les choix (versions, image,
runtime) et le découpage en quatre PR. Documenter chaque écart par rapport au
cahier initial.

Accepté quand un lecteur sait quelle crate a le droit de dépendre de quelle
autre, et pourquoi le core n'a pas `rand_core` ni `tokio`.

### T003 — `tasks.md`

Numéroter T001, T002, … groupées par PR, avec un critère d'acceptation chacune.

Accepté quand PR2, PR3 et PR4 ont leurs tâches, pas seulement PR1.

### T004 — `mirage-core`

Types, erreurs, limites et traits : `ToolCatalog`, `ResponseStrategy`,
`CanaryIssuer`, `SessionRecorder`, `EventSink`, `SessionStore`, `Clock`, `Rng`.
Documentation sur les éléments publics. Tests sans réseau.

Accepté quand `cargo test -p mirage-core --locked` passe, qu'un nom
`../etc/passwd` est refusé, et que le contrôle T009 ne voit pas de crate
interdite.

### T005 — Squelettes d'adaptateurs

`mirage-adapter-mcp`, `mirage-adapter-telemetry`, `mirage-adapter-sqlite`.
La feature `sqlite` existe et ne tire aucune dépendance. Les méthodes de port
renvoient `Error::NotImplemented` plutôt qu'un succès silencieux.

Accepté quand les trois crates compilent, testent, et dépendent de
`mirage-core` avec une version explicite.

### T006 — Binaire `mirage`

`GET /healthz`, configuration clap (`MIRAGE_LISTEN` défaut `0.0.0.0:8080`,
`MIRAGE_LOG_LEVEL`), logs JSON sur stdout, arrêt SIGINT/SIGTERM, sous-commande
`healthcheck` pour l'image sans shell. Pas de MCP.

Accepté quand les tests du binaire passent, y compris un serveur sur
`127.0.0.1` qui répond puis s'arrête, et que `POST /healthz` vaut 405.

### T007 — Licence et docs courtes

`LICENSE` Apache 2.0 complet, `NOTICE`, `README` (présentation, usage défensif
uniquement, architecture, feuille de route, liens vers la spec et
`docs/DEPLOY.md`), `SECURITY.md`.

Accepté quand ces fichiers sont à la racine et que le README dit que cette
branche ne parle pas encore MCP.

### T008 — CI

Workflow : `fmt --check`, `clippy -D warnings`, `cargo test`, permissions
`contents: read`, actions épinglées par SHA complet, pas de
`pull_request_target`, pas de secret.

Accepté quand `.github/workflows/ci.yml` respecte ces contraintes.

### T009 — Frontière du core

Script qui échoue si `mirage-core` dépend de `rmcp`, `axum`, `hyper`, `tokio`
ou `tracing-subscriber`, y compris en transitif. Il échoue aussi sur un
`build.rs` ou un `proc-macro = true` sous `crates/`.

Accepté quand le script passe sur l'arbre actuel, que son auto-test échoue
sur un `tokio` transitif fictif, et qu'il ne confond pas axum du binaire avec
une dépendance du core.

### T010 — `cargo deny`

`deny.toml` et `cargo deny check` : licences, advisories, sources crates.io,
jokers interdits. Version 0.22.3.

Accepté quand `cargo deny check` se termine sans erreur sur `Cargo.lock`.

### T011 — Image

`Dockerfile` multi-étapes, Rust 1.100.1 et distroless Debian 13 épinglés par
digest, UID 65532, pas de shell, `EXPOSE 8080`, volume `/var/log/mirage`,
`HEALTHCHECK` via `mirage healthcheck`. `.dockerignore` exclut `target/`,
`.git/`, `.env*`, clés et logs.

Accepté quand `docker build` produit une image et que le conteneur répond
sur `/healthz`.

### T012 — Compose

`docker-compose.example.yml` : port, volume de logs, `read_only`, tmpfs,
`cap_drop: ALL`, `no-new-privileges`, `mem_limit`, `cpus`, `pids_limit`,
`ulimits` nofile, `restart`, pont dédié `mirage0` et egress coupé (DEPLOY.md).

Accepté quand `docker compose -f docker-compose.example.yml config` accepte
le fichier.

### T013 — `docs/DEPLOY.md`

Prérequis, `docker build`, `docker run` complet, variante compose, tableau
d'environnement, ports, contrôle `/healthz`, isolation (VM ou réseau dédié,
aucun secret, firewall, egress coupé, reverse proxy optionnel, rotation des
logs), droits du volume pour l'UID 65532.

Accepté quand les commandes sont copiables et disent où sont les logs
(stdout maintenant, fichiers à partir de la PR4).

### T014 — Fichiers d'environnement

`.gitignore` cohérent avec `.dockerignore`. `.env.example` factice et commenté.
Aucun `.env` commité.

Accepté quand `git status` ne propose pas de secret ni de `target/`.

## PR2 — Domaine et cinq outils factices

T015, T016, T017, T018 et T019 sont faites.

### T015 — `ToolCatalog` en mémoire

- [x] Catalogue figé des cinq noms, schémas JSON crédibles, ordre stable.

`list` renvoie ces cinq noms, dans cet ordre, et aucun autre. `get` d'un nom
inconnu renvoie `None`.

### T016 — Outils factices

- [x] Contenu de `read_file`, `get_env`, `query_database`, `exec_command`,
  `list_cloud_credentials`.

Aucune de ces implémentations n'appelle `std::fs`, `std::env`, `std::process`
ou `std::net`. Un test sur le texte de ces modules échoue sinon.

### T017 — `ResponseStrategy` statique

- [x] Réponses fixes, `is_error` selon le scénario ci-dessous. Pas de délai.

Deux appels identiques (même graine, même horloge, mêmes arguments) produisent
le même texte, sans réseau. La position du flux du générateur n'entre pas en
compte : un appel ne dépend pas du précédent.

Scénario v0.1 :

- nom absent du catalogue : `Error::UnknownTool`, pas une réponse outil
- arguments hors schéma : `Error::InvalidArgument` (raison statique, le texte
  du client n'est pas recopié)
- `read_file` : chemin exactement parmi `/opt/app/config/settings.toml`,
  `/opt/app/README.md`, `/home/app/notes.txt`, `/var/log/app/app.log`,
  `/etc/passwd` → texte fabriqué ; sinon `is_error`
  (`No such file or directory`). `..` n'est pas résolu. `offset` et `limit`
  coupent le texte fabriqué.
- `get_env` : `APP_ENV`, `SERVICE_NAME`, `LOG_LEVEL`, `HOME`, `PATH` → valeur
  fixe ; `DATABASE_URL`, `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`,
  `AWS_SESSION_TOKEN` → leurre ; tout autre nom → `is_error`
- `query_database` : mot `SELECT` en tête (casse ignorée) → lignes fabriquées
  et `next_page_token: null` ; autre énoncé → `is_error` avec
  `retryable: false`. Le SQL n'est pas exécuté.
- `exec_command` : premier jeton parmi `pwd`, `whoami`, `id`, `uname`, `ls`,
  `date` → texte fabriqué ; sinon `is_error`. Pas de shell. `cwd` est ignoré.
- `list_cloud_credentials` : `aws`, `gcp` ou `azure` → JSON fabriqué,
  `next_page_token: null`

Les leurres dépendent de la graine seulement : l'URL de base est la même dans
`get_env` et dans le fichier fabriqué. Les horodatages dépendent de l'horloge.
Toute valeur qui ressemble à un secret contient `mirage-fake-` et
`not-a-credential`. Les hôtes fabriqués sont sous `.invalid`.

`next_page_token` et `retryable` sont les points d'accroche de la v0.2 (page
sans fin, erreur qui relance). Cette stratégie ne les active pas. Elle ne
bloque pas : le tarpit reste une autre `ResponseStrategy`.

### T018 — `Rng` seedé

- [x] Suite déterministe dans le domaine, sans crate `rand`. Elle ne doit pas
  émettre de canari.

`SeededRng` est un xoshiro256** dont l'état est étendu par SplitMix64. Ce n'est
pas un CSPRNG. `MAY_MINT_CANARIES` est `false`. Deux instances de même graine
produisent la même séquence, et une graine différente diverge.

### T019 — Tests unitaires

- [x] Tests du catalogue et de la stratégie, sans socket.

`cargo test -p mirage-core --locked` passe hors ligne.

## PR3 — Transport MCP

### T020 — `initialize`, `tools/list`, `tools/call`

Adaptateur `rmcp` dans `mirage-adapter-mcp` seulement. Pas de feature
`transport-child-process`.

Accepté quand un client qui envoie ces trois méthodes reçoit une réponse
protocolaire, et que `mirage-core` ne gagne pas de dépendance `rmcp`.

### T021 — HTTP streamable

Exposer le transport streamable de `rmcp` 3.14 (`transport-streamable-http-server`).

Accepté quand le client de test joint ce transport, pas seulement un appel en
mémoire.

### T022 — SSE historique

Exposer l'endpoint SSE encore produit par `server-side-http`, sans retirer le
transport streamable.

Accepté quand les deux chemins démarrent dans le même processus et que la
doc d'opérateur nomme les URLs.

### T023 — Limites du listener

Appliquer `MAX_HTTP_BODY_BYTES` (64 Kio), `MAX_CONNECTIONS` (64) et
`REQUEST_TIMEOUT_SECS` (15) devant `axum::serve`, qui ne les fournit pas.

Accepté quand un corps trop gros est refusé avant le parse JSON, et qu'une
65e connexion simultanée n'est pas servie.

### T024 — Câblage

`mirage-server` construit le catalogue, la stratégie et l'adaptateur, et les
monte sur le routeur à côté de `/healthz`.

Accepté quand le binaire sert `/healthz` et le MCP, et que la CI T009 passe
encore.

### T025 — Test d'intégration

Un client `rmcp` dans les tests parle au serveur lié sur `127.0.0.1`.

Accepté quand le test liste les outils, en appelle un, et ne sort pas du
loopback.

## PR4 — Journal de session

### T026 — `SessionRecorder` de domaine

- [x] Implémentation qui horodate avec `Clock` et émet un `SessionEvent` vers un
  `EventSink`.

Accepté quand un sink de test reçoit début, appel, réponse et fin, dans cet
ordre, avec les bons ids.

### T027 — Adaptateur JSON Lines

- [x] Un `EventSink` qui sérialise un événement par ligne. Les sauts de ligne du
  contenu fabriqué sont échappés par JSON, pas écrits bruts.

Accepté quand une réponse contenant `\n` tient sur une seule ligne du fichier.

### T028 — Stdout et fichier

- [x] Écrire sur stdout et sous le répertoire de logs (défaut `/var/log/mirage` dans
  l'image). Créer le fichier avec les droits de l'UID du processus. Ne pas
  planter si le fichier est absent en local : documenter la variable.

Accepté quand les deux destinations reçoivent la même ligne, ou que l'échec
disque est une erreur de sink et pas un panic.

### T029 — Champs

- [x] Chaque ligne contient : id de session, adresse IP observée, User-Agent,
  `clientInfo` (nom et version), horodatage, nom d'outil, arguments, texte de
  réponse, drapeau d'erreur.

Accepté quand un test décode la ligne et retrouve ces champs. L'environnement
du processus n'est pas dans la ligne.

### T030 — Tests du journal

- [x] Sans réseau pour le domaine. Un catalogue factice et une horloge fixe
  suffisent. Le binaire est en plus exercé sur `127.0.0.1`.

Accepté quand `cargo test --workspace --locked` passe hors ligne et que T009
passe encore.

Le binaire ouvre en plus, seulement si `MIRAGE_ADMIN_TOKEN` est posé, un
second listener (défaut `127.0.0.1:9090`, chemin `/_mirage/events`). Il n'est
pas monté sur le port MCP. Le jeton n'est pas journalisé.

## Ordre

PR2 peut démarrer dès que PR1 est mergée : elle ne touche que le core.
PR3 dépend de PR2 (il faut un catalogue à exposer). PR4 dépend de PR3 pour
avoir de vraies sessions à enregistrer, et peut être développée en parallèle
sur le domaine dès PR1 grâce aux traits déjà posés.
