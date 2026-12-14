//! `mirage` binary: HTTP health server and, in later revisions, the composition root.
//!
//! This build does not speak MCP. It binds the configured address, serves
//! `GET /healthz`, writes JSON logs to stdout, and leaves on SIGTERM or SIGINT.

mod config;
mod health;
mod serve;

use std::process::ExitCode;

use clap::Parser;
use config::Cli;
use serve::{build_runtime, init_tracing, run};

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => err.exit(),
    };

    if cli.is_healthcheck() {
        return health::run_healthcheck(cli.listen);
    }

    if let Err(err) = init_tracing(&cli.log_level) {
        eprintln!("mirage: {err}");
        return ExitCode::FAILURE;
    }

    let runtime = match build_runtime() {
        Ok(runtime) => runtime,
        Err(err) => {
            tracing::error!(error = %err, "failed to build the runtime");
            return ExitCode::FAILURE;
        }
    };

    match runtime.block_on(run(cli.listen)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!(error = %err, "server stopped");
            ExitCode::FAILURE
        }
    }
}
