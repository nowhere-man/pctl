mod app;
mod cli;
mod core;
mod desktop;
mod download;
mod geoip;
mod mihomo;
mod node;
mod state;
mod subscription;
mod update;

use clap::Parser;

fn main() -> std::process::ExitCode {
    match app::run(cli::Cli::parse().command) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("pctl: {err:#}");
            std::process::ExitCode::FAILURE
        }
    }
}
