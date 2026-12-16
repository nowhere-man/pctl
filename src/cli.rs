use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};
use console::{Alignment, Key, Term, measure_text_width, pad_str, style, truncate_str};
use std::{
    io::{self, BufRead, IsTerminal, Read, Write},
    sync::mpsc,
    thread,
    time::Duration,
};

#[derive(Parser)]
#[command(
    name = "pctl",
    version,
    about = "Manage Mihomo, subscriptions and nodes"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Start Mihomo, enable the system proxy and pick a node
    Start,
    /// Disable the system proxy and stop Mihomo
    Stop,
    /// Restart Mihomo and pick a node
    Restart,
    /// Show runtime status
    Status,
    /// Show the latest core logs
    Logs,
    /// Enable the proxy in this terminal (shell function)
    On,
    /// Clear the proxy in this terminal (shell function)
    Off,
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
    /// Start Mihomo, enable the system proxy and select the fastest node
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
    Cleanup,
    #[command(hide = true)]
    RunCore,
    #[command(hide = true)]
    LogSink,
}

#[derive(Subcommand)]
pub enum Sub {
    /// Add a subscription from a URL
    Add,
    /// List subscriptions
    List,
    /// Switch the active subscription
    Use { number: Option<u64> },
    /// Refresh a subscription and pick a node if active and running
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
    let stdin = io::stdin();
    if stdin.is_terminal() {
        eprint!("Subscription URL: ");
        io::stderr().flush()?;
    }
    let mut line = String::new();
    stdin.lock().take(8195).read_line(&mut line)?;
    ensure!(
        line.trim_end_matches(['\r', '\n']).len() <= 8192,
        "subscription URL is too long"
    );
    let url = line.trim();
    ensure!(!url.is_empty(), "subscription URL is required");
    Ok(url.to_owned())
}

pub fn wait<T>(message: &str, work: impl FnOnce() -> T) -> T {
    let term = Term::stderr();
    if !term.is_term() || std::env::var("TERM").is_ok_and(|v| v == "dumb") {
        return work();
    }
    thread::scope(|scope| {
        let (done, signal) = mpsc::channel::<()>();
        scope.spawn(move || {
            let waiting = |ms| {
                signal.recv_timeout(Duration::from_millis(ms))
                    == Err(mpsc::RecvTimeoutError::Timeout)
            };
            if !waiting(500) {
                return;
            }
            let width = usize::from(term.size().1.saturating_sub(3).max(1));
            let label = truncate_str(message, width, "…");
            for frame in "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏".chars().cycle() {
                let _ = term.write_str(&format!("\r{frame} {label}"));
                if !waiting(80) {
                    break;
                }
            }
            let _ = term.clear_line();
        });
        let result = work();
        drop(done);
        result
    })
}

pub fn status(rows: &[(&str, String)]) {
    let width = rows.iter().map(|(key, _)| key.len()).max().unwrap_or(0);
    for (key, value) in rows {
        let value = match (*key, value.as_str()) {
            ("Mihomo", "running") | ("System proxy", "on") => style(value).green(),
            ("Mihomo", "stopped") | ("System proxy", "off") => style(value).red(),
            _ => style(value),
        };
        println!("{key:<width$}  {value}");
    }
}

pub struct Table {
    header: String,
    rows: Vec<String>,
}

impl Table {
    pub fn new<const N: usize>(header: [&str; N], rows: Vec<[String; N]>) -> Self {
        let mut widths = header.map(measure_text_width);
        for row in &rows {
            for (width, cell) in widths.iter_mut().zip(row) {
                *width = (*width).max(measure_text_width(cell));
            }
        }
        let format_row = |row: [&str; N]| {
            let mut line = String::new();
            for (i, cell) in row.iter().enumerate() {
                if i == N - 1 {
                    line.push_str(cell);
                } else {
                    line.push_str(&pad_str(cell, widths[i], Alignment::Left, None));
                    line.push_str("  ");
                }
            }
            line
        };
        Self {
            header: format_row(header),
            rows: rows
                .iter()
                .map(|r| format_row(r.each_ref().map(String::as_str)))
                .collect(),
        }
    }

    pub fn print(&self, current: Option<usize>) {
        println!("  {}", style(&self.header).bold());
        for (i, row) in self.rows.iter().enumerate() {
            println!("{} {row}", if Some(i) == current { '*' } else { ' ' });
        }
    }

    // Unreachable nodes follow all selectable rows in the latency ranking.
    pub fn choose(
        &self,
        prompt: &str,
        current: Option<usize>,
        selectable: usize,
    ) -> Result<Option<usize>> {
        let term = Term::buffered_stderr();
        ensure!(
            io::stdin().is_terminal() && term.is_term(),
            "this command needs an interactive terminal"
        );
        let mut cursor = 0;
        loop {
            let (height, width) = term.size();
            let capacity = usize::from(height.saturating_sub(3).max(1));
            let width = usize::from(width.saturating_sub(4).max(1));
            let start = cursor / capacity * capacity;
            let page = &self.rows[start..self.rows.len().min(start + capacity)];
            let title = format!("{prompt}  [{}/{}]", cursor + 1, selectable);
            term.write_line(&truncate_str(&title, width + 4, "…"))?;
            let header = truncate_str(&self.header, width, "…");
            term.write_line(&format!("    {}", style(header).for_stderr().bold()))?;
            for (offset, row) in page.iter().enumerate() {
                let i = start + offset;
                let arrow = if i == cursor { '>' } else { ' ' };
                let mark = if Some(i) == current { '*' } else { ' ' };
                term.write_line(&format!("{arrow} {mark} {}", truncate_str(row, width, "…")))?;
            }
            term.flush()?;
            let key = term.read_key_raw();
            term.clear_last_lines(page.len() + 2)?;
            term.flush()?;
            match key? {
                Key::ArrowDown | Key::Char('j') | Key::Tab => cursor = (cursor + 1) % selectable,
                Key::ArrowUp | Key::Char('k') | Key::BackTab => {
                    cursor = (cursor + selectable - 1) % selectable
                }
                Key::ArrowRight | Key::PageDown => cursor = (cursor + capacity).min(selectable - 1),
                Key::ArrowLeft | Key::PageUp => cursor = cursor.saturating_sub(capacity),
                Key::Enter | Key::Char(' ') => return Ok(Some(cursor)),
                Key::Escape | Key::CtrlC | Key::Char('q') => return Ok(None),
                _ => {}
            }
        }
    }
}
