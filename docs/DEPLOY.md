# Déployer Mirage sur un VPS

Mirage est un honeypot **défensif**. L'image répond à `GET /healthz`, parle
MCP sur `POST /mcp` (HTTP streamable) et `GET /mcp` (SSE historique), et écrit
des logs JSON sur stdout. Les outils ne lisent pas l'hôte. Construisez l'image
vous-même. Le projet ne publie pas d'image et n'a aucun secret à injecter.

Ne placez pas de clé, de jeton cloud ou de `.env` réel sur la machine. Les
canaris des versions suivantes seront créés à l'exécution.

## 1. Prérequis

- Docker (moteur officiel de la distribution, ou Docker Engine). L'utilisateur
  doit pouvoir lancer `docker`. Sinon, préfixez `sudo`.
- Git.
- Un hôte isolé : VM ou VLAN dédié. Pas la machine qui porte vos secrets.
- Rust n'est pas nécessaire sur le VPS. L'image contient le compilateur.

Les commandes supposent un clone de la branche de cette PR :

```bash
git clone https://github.com/Leyukaka/mirage-mcp.git
cd mirage-mcp
git checkout cursor/001-pr3-mcp-transport-65cb
```

## 2. Construire

```bash
docker build -t mirage:local .
```

L'étape de compilation est un binaire release (LTO mince). Comptez plusieurs
minutes la première fois. Les couches suivantes réutilisent les dépendances
tant que `Cargo.lock` ne change pas.

Vérifiez le digest des bases dans le `Dockerfile` (`rust:1.100.1-trixie` et
`gcr.io/distroless/cc-debian13:nonroot`) avant de faire confiance à un miroir.

## 3. Lancer

Le processus **dans** le conteneur écoute `0.0.0.0:8080` pour que Docker puisse
publier le port. Sur l'hôte, le port n'est lié qu'à `127.0.0.1`.

Le pont `mirage0` est dédié à Mirage. La règle `DOCKER-USER` jette ce qui
sortirait de ce pont vers le reste du réseau. Le probe de santé et `curl`
depuis l'hôte passent par le port publié, pas par cette sortie.

Un réseau `--internal` semblerait plus simple, mais sur Docker 29 il n'installe
pas le port publié (`docker port` reste vide, `curl` est refusé). N'utilisez
pas `--internal` tant que `docker port` ne montre pas `127.0.0.1:8080`.

```bash
docker network inspect mirage-net >/dev/null 2>&1 || docker network create \
  --opt com.docker.network.bridge.name=mirage0 \
  mirage-net

sudo iptables -C DOCKER-USER -i mirage0 -j DROP 2>/dev/null || \
  sudo iptables -I DOCKER-USER -i mirage0 -j DROP

docker run -d \
  --name mirage \
  --network mirage-net \
  --read-only \
  --cap-drop ALL \
  --security-opt no-new-privileges:true \
  --memory 256m \
  --cpus 1 \
  --pids-limit 128 \
  --ulimit nofile=1024:2048 \
  --tmpfs /tmp:rw,noexec,nosuid,nodev,size=16m \
  --log-driver json-file \
  --log-opt max-size=10m \
  --log-opt max-file=3 \
  -v mirage-logs:/var/log/mirage \
  -p 127.0.0.1:8080:8080 \
  --restart unless-stopped \
  mirage:local
```

Arrêt propre (SIGTERM, le binaire l'attend) :

```bash
docker stop mirage
```

Relance : `docker start mirage`. Suppression : `docker rm -f mirage`.

### Volume et UID

L'image tourne avec l'UID **65532** (utilisateur `nonroot` de distroless, figé
numériquement). Le volume nommé `mirage-logs` est initialisé avec le contenu
de `/var/log/mirage` et donc avec ce propriétaire.

Pour un montage du disque de l'hôte, le répertoire doit être à cet UID, sinon
le processus ne pourra pas y écrire quand la PR4 ajoutera le fichier :

```bash
mkdir -p "$PWD/mirage-logs"
sudo chown 65532:65532 "$PWD/mirage-logs"
```

Remplacez alors `-v mirage-logs:/var/log/mirage` par
`-v "$PWD/mirage-logs:/var/log/mirage"`.

Cette PR n'écrit pas de session dans ce dossier. Il contient un `README` qui
le dit. Les logs d'exploitation sont sur stdout.

## 4. Compose

Même durcissement, fichier d'exemple (un `docker compose up` sans `-f` ne le
prend pas) :

```bash
docker compose -f docker-compose.example.yml up -d --build
docker compose -f docker-compose.example.yml ps
docker compose -f docker-compose.example.yml logs -f mirage
docker compose -f docker-compose.example.yml down
```

## 5. Vérifier

```bash
curl -fsS http://127.0.0.1:8080/healthz
docker inspect --format '{{.State.Health.Status}}' mirage
docker logs mirage
```

Réponse attendue :

```json
{"status":"ok"}
```

`docker logs` montre des lignes JSON (`mirage listening`, avec
`streamable_http` et `legacy_sse`). `docker inspect` passe à `healthy` après
le premier `HEALTHCHECK` (sous 30 s, délai de grâce 5 s). L'image n'a pas de
shell : le check exécute `/usr/local/bin/mirage healthcheck`.

| URL dans le conteneur | Rôle |
| --- | --- |
| `GET http://127.0.0.1:8080/healthz` | `{"status":"ok"}`. |
| `POST http://127.0.0.1:8080/mcp` | MCP streamable HTTP. |
| `GET http://127.0.0.1:8080/mcp` | SSE historique. `Accept: text/event-stream` et `Mcp-Session-Id` après `initialize`. |

Les deux transports MCP tournent dans le même processus. Un chemin inconnu
répond 404. Le `Host` accepté est `localhost`, `127.0.0.1` ou `::1` (le port
peut varier). Un reverse proxy doit envoyer `Host: 127.0.0.1`.

## 6. Variables

| Variable | Défaut | Rôle |
| --- | --- | --- |
| `MIRAGE_LISTEN` | `0.0.0.0:8080` | Adresse **dans** le conteneur. Laissez `0.0.0.0` pour que `-p` atteigne le processus. `127.0.0.1` dans le conteneur rendrait le port publié injoignable. |
| `MIRAGE_LOG_LEVEL` | `info` | `error`, `warn`, `info`, `debug`, `trace` ou `off`. Pas une directive libre. |
| `MIRAGE_MAX_CONNECTIONS` | `64` | Connexions TCP simultanées. La suivante est fermée sans réponse HTTP. 1 à 64. |
| `MIRAGE_MAX_BODY_BYTES` | `65536` | Corps HTTP maximal, refusé avant le parse JSON. 1 à 65536. |
| `MIRAGE_REQUEST_TIMEOUT_SECS` | `15` | Délai d'une requête. 1 à 15. |
| `MIRAGE_IDLE_TIMEOUT_SECS` | `15` | Délai sans octet lu ni écrit sur une connexion. 1 à 60. |

Le port publié sur l'hôte est celui de `-p` (ici `127.0.0.1:8080`). Le changer
ne demande pas de reconstruire l'image.

`RUST_LOG` est ignoré.

## 7. Où sont les logs

| Destination | Maintenant (PR1) | Plus tard (PR4) |
| --- | --- | --- |
| stdout | JSON du serveur. `docker logs mirage`, ou le volume de logs du démon Docker (`/var/lib/docker/containers/…`). | Les événements de session en JSON Lines, en plus. |
| `/var/log/mirage` | README seulement. | Fichier JSON Lines, même UID 65532. |

Rotation : `max-size=10m` et `max-file=3` sur le pilote `json-file` (commande
`docker run` ci-dessus, et le fichier compose). Ce plafond borne stdout. Il ne
remplace pas une rotation du fichier de la PR4 : prévoyez `logrotate` sur
l'hôte pour le montage bind, en copiant puis en tronquant, sans tuer le
processus.

## 8. Isolation

- VM ou machine dédiée, ou au minimum un VLAN / une interface qui ne joint pas
  le réseau où vivent vos identifiants.
- Aucun secret réel sur l'hôte : pas de clé cloud, pas de kubeconfig, pas de
  `.env` de production à côté du clone.
- Pare-feu de l'hôte : SSH limité à votre adresse, et **pas** d'ouverture de
  8080 vers Internet. Le `-p 127.0.0.1:8080:8080` ne sert qu'aux contrôles
  locaux. Pour regarder depuis ailleurs, un tunnel SSH suffit
  (`ssh -L 8080:127.0.0.1:8080`).
- Egress coupé : la règle `iptables -I DOCKER-USER -i mirage0 -j DROP` refuse
  le trafic qui quitte le pont. Les paquets vers l'hôte (le proxy du port
  publié sur `127.0.0.1`) ne passent pas par cette chaîne FORWARD, donc
  `curl` local continue de répondre. La règle ne survit pas à un reboot :
  enregistrez-la (`netfilter-persistent` ou une unité systemd). Sur un hôte
  qui n'a pas la couche `iptables`, posez l'équivalent dans le hook forward
  nftables pour `iifname mirage0`.
- Ne pas utiliser `--network host`.
- Ne pas repasser des capacités (`NET_BIND_SERVICE` est inutile : le port 8080
  est non privilégié).
- Reverse proxy optionnel, sur l'hôte, devant `127.0.0.1:8080`, si vous voulez
  TLS. Le proxy ne doit pas réinjecter de secret dans les en-têtes journalisés.
  Mirage ne termine pas TLS lui-même.
- `docker stop` envoie SIGTERM. Le binaire s'arrête. `--restart unless-stopped`
  ne le relance pas après un stop explicite ; il le relance après un crash ou
  un reboot de l'hôte si le démon Docker démarre.

## 9. Ce que cette image ne fait pas

Pas de lecture de fichiers, pas de commande, pas de variable d'environnement
réelle, pas de canari. Les cinq outils répondent avec des données fabriquées.
Le journal de session (fichier et stdout) est la PR suivante. Les limites de
conteneur restent celles du tableau ci-dessus.
