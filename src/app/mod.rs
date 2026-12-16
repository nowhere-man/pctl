mod activate;
mod lifecycle;

use crate::{
    cli::{self, Command, Core, Filter, Geoip, Sub},
    core, desktop, download, geoip,
    mihomo::{Controller, config, logs, process},
    node,
    state::{Paths, State, Subscription, atomic},
    subscription::{self, Profile},
    update,
};
use anyhow::{Context, Result, bail, ensure};
use std::{collections::HashMap, fs, io::Write};

#[derive(Clone, Copy, PartialEq)]
enum Selection {
    Restore,
    Deferred,
}

pub fn run(cmd: Command) -> Result<()> {
    match cmd {
        Command::Version => {
            println!("pctl v{}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Command::On | Command::Off => {
            bail!("load the pctl shell function first, then reopen your Bash or Zsh terminal")
        }
        _ => {}
    }
    let p = Paths::new()?;
    // The stop hook runs while the stop command owns the state lock.
    match cmd {
        Command::Cleanup => return desktop::disable(&p),
        Command::Stop => {
            let _lock = p.lock()?;
            cli::wait("Stopping Mihomo", || lifecycle::stop(&p))?;
            return lifecycle::status(&p, &p.load()?);
        }
        Command::RunCore => return process::run_core(&p),
        Command::LogSink => return logs::capture(&p.dir, std::io::stdin().lock()),
        Command::Logs => {
            println!("{}", cli::wait("Reading logs", || logs::recent(&p.dir))?);
            return Ok(());
        }
        Command::Core(Core::Version) => {
            println!(
                "Mihomo {}",
                cli::wait("Reading Mihomo version", || core::version(&p.core()))?
            );
            return Ok(());
        }
        Command::Sub(Sub::Add) => {
            let url = cli::input_url()?;
            let _lock = p.lock()?;
            let mut state = p.load()?;
            let id = state.next_id.max(1);
            state.next_id = id.checked_add(1).context("subscription id overflow")?;
            if state.subscriptions.is_empty() {
                state.active_id = Some(id);
            }
            state.subscriptions.push(Subscription {
                id,
                url,
                applied_filter: String::new(),
                selected: None,
            });
            return refresh(&p, state, id, true, Selection::Restore);
        }
        Command::Sub(Sub::Use { number: None }) => {
            let before = p.load()?;
            ensure!(!before.subscriptions.is_empty(), "run pctl sub add first");
            let Some(index) = list(&before).choose(
                "Select a subscription",
                current(&before),
                before.subscriptions.len(),
            )?
            else {
                return Ok(());
            };
            let _lock = p.lock()?;
            let state = p.load()?;
            ensure!(
                state == before,
                "subscriptions changed, please choose again"
            );
            return switch(&p, state, before.subscriptions[index].id);
        }
        Command::Select | Command::Test => return nodes(&p, cmd, p.lock()?),
        _ => {}
    }
    let lock = p.lock()?;
    let mut s = p.load()?;
    match cmd {
        Command::Start | Command::Restart | Command::Auto => {
            cli::wait("Starting Mihomo", || {
                if matches!(cmd, Command::Restart) {
                    lifecycle::stop(&p)?;
                }
                lifecycle::start(&p, &mut s, Selection::Deferred)
            })?;
            if matches!(cmd, Command::Auto) {
                return nodes(&p, cmd, lock);
            }
            nodes(&p, Command::Select, lock)?;
            lifecycle::status(&p, &p.load()?)
        }
        Command::Status => lifecycle::status(&p, &s),
        Command::Sub(Sub::List) => {
            if s.subscriptions.is_empty() {
                println!("No subscriptions yet");
            } else {
                list(&s).print(current(&s));
            }
            Ok(())
        }
        Command::Sub(Sub::Use { number: Some(id) }) => switch(&p, s, id),
        Command::Sub(Sub::Update { number }) => {
            let id = number
                .or(s.active_id)
                .context("choose a subscription first")?;
            let active = s.active_id == Some(id);
            refresh(&p, s, id, true, Selection::Deferred)?;
            if active && process::running() {
                nodes(&p, Command::Select, lock)?;
            }
            Ok(())
        }
        Command::Sub(Sub::Remove { number }) => {
            cli::wait("Removing subscription", || activate::remove(&p, s, number))
        }
        Command::Filter(Filter::Show) => {
            println!("{}", s.filter);
            Ok(())
        }
        Command::Filter(action) => {
            s.filter = match action {
                Filter::Set { expression } => expression,
                _ => String::new(),
            };
            node::Filter::parse(&s.filter)?;
            if let Some(id) = s.active_id {
                refresh(&p, s, id, true, Selection::Restore)
            } else {
                p.save(&s)
            }
        }
        Command::Geoip(action) => {
            if matches!(action, Geoip::Download) && geoip::available(&p.db()) {
                println!("GeoIP database is ready");
                return Ok(());
            }
            cli::wait("Downloading and applying GeoIP", || {
                let data = geoip::fetch()?;
                if let Some(id) = s.active_id {
                    activate::apply(&p, s, id, cached(&p, id)?, Some(&data), Selection::Restore)
                } else {
                    atomic(&p.db(), &data)
                }
            })?;
            println!("GeoIP database is ready");
            Ok(())
        }
        Command::Core(op) => {
            let (message, release) = cli::wait("Checking Mihomo version", || {
                core::check(&p, matches!(op, Core::Install))
            })?;
            println!("{message}");
            let Some(release) = release else {
                return Ok(());
            };
            if matches!(op, Core::Check) {
                return Ok(());
            }
            cli::wait("Downloading and installing Mihomo", || {
                let exe = core::prepare(&p, &release)?;
                let live = process::running();
                if live {
                    lifecycle::stop(&p)?;
                }
                let result = download::replace(&p.core(), exe, || {
                    if live {
                        lifecycle::start(&p, &mut s, Selection::Restore)?;
                    }
                    Ok(())
                });
                if result.is_err() && live {
                    lifecycle::stop(&p)?;
                    lifecycle::start(&p, &mut p.load()?, Selection::Restore)
                        .context("failed to restart the previous core")?;
                }
                result
            })?;
            println!("Mihomo {} installed", release.tag_name);
            Ok(())
        }
        Command::Update => {
            let message = cli::wait("Updating pctl", || update::run(&p))?;
            println!("{message}");
            Ok(())
        }
        _ => unreachable!(),
    }
}

fn current(s: &State) -> Option<usize> {
    s.subscriptions
        .iter()
        .position(|sub| Some(sub.id) == s.active_id)
}

fn list(s: &State) -> cli::Table {
    cli::Table::new(
        ["ID", "Host"],
        s.subscriptions
            .iter()
            .map(|sub| [sub.id.to_string(), subscription::host(&sub.url)])
            .collect(),
    )
}

fn switch(p: &Paths, mut s: State, id: u64) -> Result<()> {
    if s.active_id == Some(id) {
        return Ok(());
    }
    s.active_id = Some(id);
    refresh(p, s, id, false, Selection::Restore)
}
fn refresh(p: &Paths, mut s: State, id: u64, force: bool, selection: Selection) -> Result<()> {
    let count = cli::wait("Applying subscription", || -> Result<_> {
        let idx = s.index(id)?;
        let sub = &mut s.subscriptions[idx];
        let profile = if force || sub.applied_filter != s.filter || !p.cache(id).exists() {
            let data = subscription::fetch(&sub.url)?;
            let profile = Profile::parse(&data)?.filtered(&node::Filter::parse(&s.filter)?)?;
            sub.applied_filter = s.filter.clone();
            profile
        } else {
            cached(p, id)?
        };
        let count = profile.main_group()?.proxies.len();
        activate::apply(p, s, id, profile, None, selection)?;
        Ok(count)
    })?;
    println!("Subscription {id}: {count} candidate nodes");
    Ok(())
}
fn cached(p: &Paths, id: u64) -> Result<Profile> {
    Profile::parse(
        &fs::read(p.cache(id)).context("cannot read the cached config, run pctl sub update")?,
    )
}
fn validate(p: &Paths, bytes: &[u8]) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(&p.dir)?;
    tmp.write_all(bytes)?;
    config::validate(p, &p.core(), tmp.path())
}

fn restore_node(s: &mut State, profile: &Profile, c: &Controller) -> Result<()> {
    let group = profile.main_group()?;
    let idx = s.index(s.active()?)?;
    let selected = &mut s.subscriptions[idx].selected;
    let target = if let Some(saved) = selected.as_ref().filter(|v| group.proxies.contains(v)) {
        saved.clone()
    } else {
        node::rank(&group.proxies, |n| c.delay(n))
            .into_iter()
            .find(|(_, v)| v.is_some())
            .context("no reachable node")?
            .0
            .to_owned()
    };
    c.select(&group.name, &target)?;
    *selected = Some(target);
    Ok(())
}

fn nodes(p: &Paths, cmd: Command, lock: fs::File) -> Result<()> {
    let mut s = p.load()?;
    let id = s.active()?;
    let data = fs::read(p.cache(id))?;
    let profile = Profile::parse(&data)?;
    let group = profile.main_group()?;
    let c = Controller::new(p)?;
    let (old, ranked) = cli::wait("Measuring latency", || -> Result<_> {
        ensure!(process::running() && c.ready(), "run pctl start first");
        let old = c.current(&group.name)?;
        // Snapshot the active group under the lock, then recheck it on confirmation.
        drop(lock);
        Ok((old, node::rank(&group.proxies, |n| c.delay(n))))
    })?;
    let kinds: HashMap<_, _> = profile
        .proxies
        .iter()
        .map(|proxy| (proxy.name.as_str(), proxy.kind.as_str()))
        .collect();
    let rows = ranked
        .iter()
        .map(|&(name, delay)| {
            let latency = delay.map_or_else(|| "timeout".into(), |ms| format!("{ms} ms"));
            let kind = kinds
                .get(name)
                .copied()
                .filter(|k| !k.is_empty())
                .unwrap_or("-");
            [latency, kind.to_owned(), name.to_owned()]
        })
        .collect();
    let table = cli::Table::new(["Latency", "Type", "Node"], rows);
    let current = ranked.iter().position(|&(name, _)| name == old);
    let available = ranked.partition_point(|(_, d)| d.is_some());
    if matches!(cmd, Command::Test) || available == 0 {
        table.print(current);
        ensure!(
            matches!(cmd, Command::Test),
            "no reachable node, the current selection is unchanged"
        );
        return Ok(());
    }
    let idx = if matches!(cmd, Command::Select) {
        let Some(idx) = table.choose("Select a node", current, available)? else {
            return Ok(());
        };
        idx
    } else {
        0
    };
    let target = ranked[idx].0;
    cli::wait("Selecting node", || -> Result<()> {
        let _lock = p.lock()?;
        ensure!(
            p.load()? == s && fs::read(p.cache(id))? == data && c.current(&group.name)? == old,
            "subscription or node changed, please choose again"
        );
        let index = s.index(id)?;
        s.subscriptions[index].selected = Some(target.into());
        if let Err(err) = c.select(&group.name, target).and_then(|_| p.save(&s)) {
            c.select(&group.name, &old)
                .context("failed to restore the previous node")?;
            return Err(err);
        }
        Ok(())
    })?;
    table.print(Some(idx));
    Ok(())
}
