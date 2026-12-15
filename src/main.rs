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
    let args = cli::Cli::try_parse().unwrap_or_else(|err| {
        // Clap otherwise echoes a subscription URL passed using the old syntax.
        if err.kind() == clap::error::ErrorKind::UnknownArgument
            && std::env::args_os().skip(1).take(2).eq(["sub", "add"])
        {
            eprintln!("Run pctl sub add, then paste the URL at the prompt.");
            std::process::exit(2);
        }
        err.exit()
    });
    match app::run(args.command) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("pctl: {err:#}");
            std::process::ExitCode::FAILURE
        }
    }
}
