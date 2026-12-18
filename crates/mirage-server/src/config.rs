//! Process configuration. Flags override the environment, which overrides defaults.

use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use clap::{Parser, Subcommand};
use mirage_core::limits::{MAX_CONNECTIONS, MAX_HTTP_BODY_BYTES, REQUEST_TIMEOUT_SECS};

/// Bind address inside the process. In a container this stays `0.0.0.0` so
/// Docker can publish it; the host publish address is a separate choice.
pub(crate) const DEFAULT_LISTEN: &str = "0.0.0.0:8080";

/// Idle timeout when a connection sends or receives no bytes.
///
/// The spec fixes the request timeout. The idle timeout is the same length so
/// a socket that never finishes its headers cannot sit in the accept set.
pub(crate) const DEFAULT_IDLE_TIMEOUT_SECS: u64 = REQUEST_TIMEOUT_SECS;

/// Upper bound for `--idle-timeout-secs`. Operators can only shorten it.
const MAX_IDLE_TIMEOUT_SECS: u64 = 60;

/// Default session file. An empty value, `-`, or `off` disables the file.
pub(crate) const DEFAULT_LOG_FILE: &str = "/var/log/mirage/sessions.jsonl";

/// Admin listener. Bound only when [`AdminToken`] is set, and only used by
/// that second socket. It is not mounted on [`DEFAULT_LISTEN`].
pub(crate) const DEFAULT_ADMIN_BIND: &str = "127.0.0.1:9090";

/// History route on the admin listener. The live tail is this path plus `/stream`.
pub(crate) const DEFAULT_ADMIN_PATH: &str = "/_mirage/events";

/// Seed of the decoy generator. Not a secret and not a canary.
pub(crate) const DECOY_SEED: u64 = 0x004D_4952_4147_4501;

/// Fixed clock used until the PR4 adapter reads the wall clock.
pub(crate) const DECOY_UNIX_MS: u64 = 1_700_000_000_000;

/// Command line of the `mirage` binary.
#[derive(Debug, Parser)]
#[command(
    name = "mirage",
    version = env!("CARGO_PKG_VERSION"),
    propagate_version = true,
    about = "Honeypot MCP défensif",
    long_about = "Mirage est un leurre défensif. Il ne contre-attaque pas et ne renvoie pas de vrais secrets.\nGET /healthz vérifie la vivacité. POST /mcp parle MCP (HTTP streamable). GET /mcp est l'endpoint SSE historique.\nLe journal de session est du JSON Lines sur stdout et, par défaut, dans le fichier de log.\nL'observation admin est un second listener, fermé tant que MIRAGE_ADMIN_TOKEN n'est pas posé."
)]
pub(crate) struct Cli {
    /// Sous-commande. Sans sous-commande, le serveur démarre.
    #[command(subcommand)]
    pub(crate) command: Option<Command>,

    /// Adresse d'écoute, par exemple `0.0.0.0:8080`.
    #[arg(
        long,
        env = "MIRAGE_LISTEN",
        default_value = DEFAULT_LISTEN,
        global = true,
        value_parser = parse_listen
    )]
    pub(crate) listen: SocketAddr,

    /// Niveau de log : `error`, `warn`, `info`, `debug`, `trace` ou `off`.
    #[arg(
        long,
        env = "MIRAGE_LOG_LEVEL",
        default_value = "info",
        global = true,
        value_parser = ["error", "warn", "info", "debug", "trace", "off"]
    )]
    pub(crate) log_level: String,

    /// Connexions TCP simultanées acceptées. Au-delà, la socket est fermée sans réponse.
    #[arg(
        long,
        env = "MIRAGE_MAX_CONNECTIONS",
        default_value_t = MAX_CONNECTIONS,
        global = true,
        value_parser = parse_max_connections
    )]
    pub(crate) max_connections: usize,

    /// Taille maximale du corps HTTP, en octets, refusée avant le parse JSON.
    #[arg(
        long,
        env = "MIRAGE_MAX_BODY_BYTES",
        default_value_t = MAX_HTTP_BODY_BYTES,
        global = true,
        value_parser = parse_max_body_bytes
    )]
    pub(crate) max_body_bytes: usize,

    /// Délai d'une requête HTTP, en secondes.
    #[arg(
        long,
        env = "MIRAGE_REQUEST_TIMEOUT_SECS",
        default_value_t = REQUEST_TIMEOUT_SECS,
        global = true,
        value_parser = parse_request_timeout
    )]
    pub(crate) request_timeout_secs: u64,

    /// Délai d'inactivité d'une connexion, en secondes, sans octet lu ni écrit.
    #[arg(
        long,
        env = "MIRAGE_IDLE_TIMEOUT_SECS",
        default_value_t = DEFAULT_IDLE_TIMEOUT_SECS,
        global = true,
        value_parser = parse_idle_timeout
    )]
    pub(crate) idle_timeout_secs: u64,

    /// Fichier JSON Lines des sessions. `-` ou `off` ne crée pas de fichier.
    #[arg(
        long,
        env = "MIRAGE_LOG_FILE",
        default_value = DEFAULT_LOG_FILE,
        global = true,
        value_parser = parse_log_file
    )]
    pub(crate) log_file: LogFile,

    /// Adresse du listener d'observation. Ignorée sans jeton.
    #[arg(
        long,
        env = "MIRAGE_ADMIN_BIND",
        default_value = DEFAULT_ADMIN_BIND,
        global = true,
        value_parser = parse_listen
    )]
    pub(crate) admin_bind: SocketAddr,

    /// Chemin du journal sur le listener d'observation.
    #[arg(
        long,
        env = "MIRAGE_ADMIN_PATH",
        default_value = DEFAULT_ADMIN_PATH,
        global = true,
        value_parser = parse_admin_path
    )]
    pub(crate) admin_path: String,

    /// Active le listener d'observation. Absent : le listener n'est pas lié.
    /// La valeur n'est pas journalisée.
    #[arg(
        long,
        env = "MIRAGE_ADMIN_TOKEN",
        global = true,
        hide_env_values = true,
        value_parser = parse_admin_token
    )]
    pub(crate) admin_token: Option<AdminToken>,
}

/// Operator token for the admin listener. `Debug` redacts it.
#[derive(Clone)]
pub(crate) struct AdminToken(String);

impl AdminToken {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for AdminToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("AdminToken([redacted])")
    }
}

/// Session file selection. `-` and `off` disable the file; stdout stays on.
#[derive(Clone, Debug)]
pub(crate) enum LogFile {
    /// Do not open a file.
    Disabled,
    /// Append JSON lines to this path.
    Path(PathBuf),
}

/// Ceilings applied in front of `axum::serve`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub(crate) max_connections: usize,
    pub(crate) max_body_bytes: usize,
    pub(crate) request_timeout: Duration,
    pub(crate) idle_timeout: Duration,
}

/// Sous-commandes.
#[derive(Debug, Clone, Subcommand)]
pub(crate) enum Command {
    /// Démarre le serveur HTTP. C'est aussi le défaut sans sous-commande.
    Serve,
    /// Interroge `GET /healthz` sur l'adresse de bouclage du port d'écoute.
    ///
    /// Code de sortie 0 si la réponse est HTTP 200 et contient `{"status":"ok"}`.
    /// L'image distroless n'a pas de shell : le HEALTHCHECK lance cette commande.
    Healthcheck,
}

impl Cli {
    /// `true` when the process should probe instead of serve.
    pub(crate) fn is_healthcheck(&self) -> bool {
        matches!(self.command, Some(Command::Healthcheck))
    }

    /// Listener ceilings. Values were already checked by clap.
    pub(crate) fn limits(&self) -> Limits {
        Limits {
            max_connections: self.max_connections,
            max_body_bytes: self.max_body_bytes,
            request_timeout: Duration::from_secs(self.request_timeout_secs),
            idle_timeout: Duration::from_secs(self.idle_timeout_secs),
        }
    }
}

fn parse_max_connections(raw: &str) -> Result<usize, String> {
    parse_bounded_usize(raw, 1, MAX_CONNECTIONS, "max connections")
}

fn parse_max_body_bytes(raw: &str) -> Result<usize, String> {
    parse_bounded_usize(raw, 1, MAX_HTTP_BODY_BYTES, "max body bytes")
}

fn parse_request_timeout(raw: &str) -> Result<u64, String> {
    parse_bounded_u64(raw, 1, REQUEST_TIMEOUT_SECS, "request timeout")
}

fn parse_idle_timeout(raw: &str) -> Result<u64, String> {
    parse_bounded_u64(raw, 1, MAX_IDLE_TIMEOUT_SECS, "idle timeout")
}

fn parse_bounded_usize(raw: &str, min: usize, max: usize, label: &str) -> Result<usize, String> {
    let value: usize = raw
        .parse()
        .map_err(|_| format!("{label} must be an integer"))?;
    if value < min || value > max {
        return Err(format!("{label} must be between {min} and {max}"));
    }
    Ok(value)
}

fn parse_bounded_u64(raw: &str, min: u64, max: u64, label: &str) -> Result<u64, String> {
    let value: u64 = raw
        .parse()
        .map_err(|_| format!("{label} must be an integer"))?;
    if value < min || value > max {
        return Err(format!("{label} must be between {min} and {max}"));
    }
    Ok(value)
}

fn parse_log_file(raw: &str) -> Result<LogFile, String> {
    if raw.is_empty() || raw == "-" || raw.eq_ignore_ascii_case("off") {
        return Ok(LogFile::Disabled);
    }
    if raw.len() > 512 || raw.chars().any(char::is_control) {
        return Err("log file path is invalid".into());
    }
    Ok(LogFile::Path(PathBuf::from(raw)))
}

fn parse_admin_path(raw: &str) -> Result<String, String> {
    let reserved = raw == "/" || raw == "/mcp" || raw == "/healthz";
    let bad = raw.len() > 128
        || !raw.starts_with('/')
        || raw.starts_with("//")
        || raw.ends_with('/')
        || raw.contains("..")
        || raw.contains('?')
        || raw.contains('#')
        || raw.contains('\\')
        || raw.contains(':')
        || raw.contains('*')
        || raw.contains('{')
        || raw.contains('}')
        || raw.chars().any(char::is_control)
        || reserved;
    if bad {
        return Err("admin path is invalid".into());
    }
    Ok(raw.to_owned())
}

fn parse_admin_token(raw: &str) -> Result<AdminToken, String> {
    let ascii = raw.bytes().all(|byte| (0x21..=0x7e).contains(&byte));
    if raw.is_empty() || raw.len() > 256 || !ascii {
        return Err("admin token is invalid".into());
    }
    Ok(AdminToken(raw.to_owned()))
}

fn parse_listen(raw: &str) -> Result<SocketAddr, String> {
    if raw.len() > 128 || raw.chars().any(char::is_control) {
        return Err("listen address is too long or contains a control character".into());
    }
    let addr: SocketAddr = raw
        .parse()
        .map_err(|_| "invalid socket address".to_owned())?;
    if addr.port() == 0 {
        return Err("port must be between 1 and 65535".into());
    }
    Ok(addr)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn defaults_serve_on_all_interfaces() {
        let cli = Cli::try_parse_from(["mirage"]).unwrap();
        assert!(!cli.is_healthcheck());
        assert_eq!(cli.listen, DEFAULT_LISTEN.parse::<SocketAddr>().unwrap());
        assert_eq!(cli.log_level, "info");
        let limits = cli.limits();
        assert_eq!(limits.max_connections, MAX_CONNECTIONS);
        assert_eq!(limits.max_body_bytes, MAX_HTTP_BODY_BYTES);
        assert_eq!(
            limits.request_timeout,
            Duration::from_secs(REQUEST_TIMEOUT_SECS)
        );
        assert_eq!(
            limits.idle_timeout,
            Duration::from_secs(DEFAULT_IDLE_TIMEOUT_SECS)
        );
        assert!(matches!(
            cli.log_file,
            LogFile::Path(ref path) if path == std::path::Path::new(DEFAULT_LOG_FILE)
        ));
        assert!(cli.admin_token.is_none());
        assert_eq!(
            cli.admin_bind,
            DEFAULT_ADMIN_BIND.parse::<SocketAddr>().unwrap()
        );
        assert_eq!(cli.admin_path, DEFAULT_ADMIN_PATH);
    }

    #[test]
    fn serve_subcommand_is_explicit() {
        let cli = Cli::try_parse_from(["mirage", "serve"]).unwrap();
        assert!(!cli.is_healthcheck());
    }

    #[test]
    fn healthcheck_accepts_listen_before_or_after_the_subcommand() {
        for args in [
            ["mirage", "healthcheck", "--listen", "127.0.0.1:9"],
            ["mirage", "--listen", "127.0.0.1:9", "healthcheck"],
        ] {
            let cli = Cli::try_parse_from(args).unwrap();
            assert!(cli.is_healthcheck());
            assert_eq!(cli.listen.port(), 9);
        }
    }

    #[test]
    fn rejects_port_zero_unknown_level_and_a_huge_address() {
        assert!(Cli::try_parse_from(["mirage", "--listen", "0.0.0.0:0"]).is_err());
        assert!(Cli::try_parse_from(["mirage", "--listen", "not-an-addr"]).is_err());
        assert!(Cli::try_parse_from(["mirage", "--log-level", "verbose"]).is_err());
        assert!(Cli::try_parse_from(["mirage", "--listen", &"1".repeat(200)]).is_err());
        assert!(Cli::try_parse_from(["mirage", "--max-connections", "0"]).is_err());
        assert!(Cli::try_parse_from(["mirage", "--max-connections", "65"]).is_err());
        assert!(Cli::try_parse_from(["mirage", "--max-body-bytes", "65537"]).is_err());
        assert!(Cli::try_parse_from(["mirage", "--request-timeout-secs", "0"]).is_err());
        assert!(Cli::try_parse_from(["mirage", "--request-timeout-secs", "16"]).is_err());
        assert!(Cli::try_parse_from(["mirage", "--idle-timeout-secs", "0"]).is_err());
        assert!(Cli::try_parse_from(["mirage", "--idle-timeout-secs", "61"]).is_err());
        assert!(Cli::try_parse_from(["mirage", "--admin-token", ""]).is_err());
        assert!(Cli::try_parse_from(["mirage", "--admin-token", "has space"]).is_err());
        assert!(Cli::try_parse_from(["mirage", "--admin-path", "/mcp"]).is_err());
        assert!(Cli::try_parse_from(["mirage", "--admin-bind", "127.0.0.1:0"]).is_err());
        assert!(Cli::try_parse_from(["mirage", "--log-file", &"a".repeat(600)]).is_err());
    }

    #[test]
    fn log_file_can_be_disabled_and_the_token_is_not_in_debug() {
        let disabled = Cli::try_parse_from(["mirage", "--log-file", "-"]).unwrap();
        assert!(matches!(disabled.log_file, LogFile::Disabled));
        let off = Cli::try_parse_from(["mirage", "--log-file", "off"]).unwrap();
        assert!(matches!(off.log_file, LogFile::Disabled));

        let cli = Cli::try_parse_from([
            "mirage",
            "--admin-token",
            "test-admin-token",
            "--admin-bind",
            "127.0.0.1:9091",
            "--admin-path",
            "/_mirage/events",
            "--log-file",
            "/tmp/mirage-sessions.jsonl",
        ])
        .unwrap();
        assert_eq!(
            cli.admin_token.as_ref().unwrap().as_str(),
            "test-admin-token"
        );
        let rendered = format!("{cli:?}");
        assert!(rendered.contains("redacted"));
        assert!(!rendered.contains("test-admin-token"));
    }

    #[test]
    fn limits_can_be_tightened_from_the_environment_flags() {
        let cli = Cli::try_parse_from([
            "mirage",
            "--max-connections",
            "2",
            "--max-body-bytes",
            "128",
            "--request-timeout-secs",
            "1",
            "--idle-timeout-secs",
            "30",
        ])
        .unwrap();
        let limits = cli.limits();
        assert_eq!(limits.max_connections, 2);
        assert_eq!(limits.max_body_bytes, 128);
        assert_eq!(limits.request_timeout, Duration::from_secs(1));
        assert_eq!(limits.idle_timeout, Duration::from_secs(30));
    }

    #[test]
    fn accepts_ipv6_loopback() {
        let cli = Cli::try_parse_from(["mirage", "--listen", "[::1]:8080"]).unwrap();
        assert_eq!(cli.listen, "[::1]:8080".parse::<SocketAddr>().unwrap());
    }
}
