//! `mirage` binary: composition root.
//!
//! Binds the configured address, serves `GET /healthz` and the MCP transports,
//! writes JSON logs to stdout, and leaves on SIGTERM or SIGINT.

mod admin;
mod config;
mod health;
mod listen;
mod serve;

#[cfg(test)]
mod mcp_tests;

#[cfg(test)]
mod session_tests;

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

    match runtime.block_on(run(cli)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!(error = %err, "server stopped");
            ExitCode::FAILURE
        }
    }
}
