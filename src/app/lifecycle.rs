use super::{Selection, restore_node};
use crate::{
    cli, desktop,
    mihomo::{Controller, config, process},
    state::{Paths, State, atomic},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    net::{SocketAddr, TcpStream},
    thread,
    time::Duration,
};

pub fn status(p: &Paths, s: &State) -> Result<()> {
    let rows = cli::wait("Reading status", || -> Result<_> {
        let live = process::running();
        let proxy = match desktop::status(p).unwrap_or("unavailable") {
            "pctl" => "on",
            other => other,
        };
        let mut rows = vec![
            (
                "Mihomo",
                if live { "running" } else { "stopped" }.to_owned(),
            ),
            ("System proxy", proxy.to_owned()),
            ("Proxy address", "127.0.0.1:7890".to_owned()),
        ];
        if let Ok(sub) = s.current() {
            rows.push((
                "Subscription",
                format!("{}-{}", sub.id, crate::subscription::host(&sub.url)),
            ));
            if live {
                let profile = super::cached(p, sub.id)?;
                let group = profile.main_group()?;
                rows.push(("Main group", group.name.clone()));
                rows.push(("Node", Controller::new(p)?.current(&group.name)?));
            } else {
                rows.push(("Node", "not active".to_owned()));
            }
        } else {
            rows.push(("Subscription", "none".to_owned()));
        }
        Ok(rows)
    })?;
    cli::status(&rows);
    Ok(())
}

pub fn start(p: &Paths, s: &mut State, selection: Selection) -> Result<()> {
    let sub = s.current()?;
    let profile = super::cached(p, sub.id)?;
    let client = Controller::new(p)?;
    if process::running() {
        ensure!(client.ready(), "the Mihomo controller is not ready");
    } else {
        let config = config::render(p, &profile)?;
        super::validate(p, &config)?;
        atomic(&p.config(), &config)?;
        start_core(p)?;
        if selection == Selection::Restore
            && let Err(error) = restore_node(s, &profile, &client).and_then(|_| p.save(s))
        {
            stop(p).context("start failed and the instance could not be cleaned up")?;
            return Err(error);
        }
    }
    desktop::enable(p)
        .context("Mihomo is running but the system proxy could not be set, try pctl on")?;
    Ok(())
}

pub fn start_core(p: &Paths) -> Result<()> {
    let addr = SocketAddr::from(([127, 0, 0, 1], 7890));
    ensure!(
        TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_err(),
        "port 7890 is already in use on this host"
    );
    if p.socket.exists() {
        fs::remove_file(&p.socket)?;
    }
    let client = Controller::new(p)?;
    process::start(p)?;
    for _ in 0..80 {
        if client.ready() && TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    process::stop()?;
    bail!("the core did not become ready, run pctl logs")
}

pub fn stop(p: &Paths) -> Result<()> {
    let desktop = desktop::disable(p);
    process::stop()?;
    desktop
        .context("the core stopped but the system proxy could not be disabled, retry pctl stop")?;
    Ok(())
}
