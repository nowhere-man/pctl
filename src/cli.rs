use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};
use dialoguer::{Password, Select};
use std::io::{IsTerminal, Read};

#[derive(Parser)]
#[command(
    name = "pctl",
    version,
    about = "Manage Mihomo, subscriptions and nodes",
    after_help = "Terminal proxy: pctl on / pctl off (provided by the install script)"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Start Mihomo and enable the system proxy
    Start,
    /// Disable the system proxy and stop Mihomo
    Stop,
    /// Restart Mihomo
    Restart,
    /// Show runtime status
    Status,
    /// Show the latest core logs
    Logs,
    /// Manage subscriptions
    #[command(subcommand)]
    Sub(Sub),
    /// Manage the node filter
    #[command(subcommand)]
    Filter(Filter),
    /// List nodes by latency without switching
    Test,
    /// Measure latency, then pick a node
    Select,
    /// Measure latency and switch to the fastest node
    Auto,
    /// Manage the Mihomo core
    #[command(subcommand)]
    Core(Core),
    /// Manage the optional GeoIP database
    #[command(subcommand)]
    Geoip(Geoip),
    /// Show the pctl version
    Version,
    /// Update pctl
    Update,
    #[command(hide = true)]
    On,
    #[command(hide = true)]
    Off,
    #[command(hide = true)]
    Cleanup,
}

#[derive(Subcommand)]
pub enum Sub {
    /// Add a subscription from a URL
    Add,
    /// List subscriptions
    List,
    /// Switch the active subscription
    Use { number: Option<u64> },
    /// Directly refresh a subscription (default: the active one)
    Update { number: Option<u64> },
    /// Remove a subscription
    Remove { number: u64 },
}
#[derive(Subcommand)]
pub enum Filter {
    /// Show the filter
    Show,
    /// Set the filter, e.g. 'name=JP|KR && type!=http'
    Set { expression: String },
    /// Clear the filter
    Clear,
}
#[derive(Subcommand)]
pub enum Core {
    /// Show the core version
    Version,
    /// Check for a newer core
    Check,
    /// Install the latest stable core
    Install,
    /// Update the core
    Update,
}
#[derive(Subcommand)]
pub enum Geoip {
    /// Download the database
    Download,
    /// Update the database
    Update,
}

pub fn input_url() -> Result<String> {
    let mut input = String::new();
    if std::io::stdin().is_terminal() {
        input = Password::new().with_prompt("Subscription URL").interact()?;
    } else {
        std::io::stdin().take(8193).read_to_string(&mut input)?;
    }
    ensure!(input.len() <= 8192, "subscription URL is too long");
    Ok(input.trim().to_owned())
}

pub fn choose(prompt: &str, items: &[String]) -> Result<Option<usize>> {
    ensure!(!items.is_empty(), "nothing to choose from");
    ensure!(
        std::io::stdin().is_terminal(),
        "this command needs an interactive terminal"
    );
    Ok(Select::new()
        .with_prompt(prompt)
        .items(items)
        .default(0)
        .interact_opt()?)
}
