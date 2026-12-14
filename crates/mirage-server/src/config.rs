//! Process configuration. Flags override the environment, which overrides defaults.

use std::net::SocketAddr;

use clap::{Parser, Subcommand};

/// Bind address inside the process. In a container this stays `0.0.0.0` so
/// Docker can publish it; the host publish address is a separate choice.
pub(crate) const DEFAULT_LISTEN: &str = "0.0.0.0:8080";

/// Command line of the `mirage` binary.
#[derive(Debug, Parser)]
#[command(
    name = "mirage",
    version = env!("CARGO_PKG_VERSION"),
    propagate_version = true,
    about = "Honeypot MCP défensif (cette version : GET /healthz uniquement)",
    long_about = "Mirage est un leurre défensif. Il ne contre-attaque pas et ne renvoie pas de vrais secrets.\nCette version n'expose pas le protocole MCP : seulement GET /healthz."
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
    }

    #[test]
    fn accepts_ipv6_loopback() {
        let cli = Cli::try_parse_from(["mirage", "--listen", "[::1]:8080"]).unwrap();
        assert_eq!(cli.listen, "[::1]:8080".parse::<SocketAddr>().unwrap());
    }
}
