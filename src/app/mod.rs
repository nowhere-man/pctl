mod activate;
mod lifecycle;

use crate::{
    cli::{self, Command, Core, Filter, Geoip, Sub},
    core, desktop, download, geoip,
    mihomo::{Controller, config, process},
    node,
    state::{Paths, State, Subscription, atomic},
    subscription::{self, Profile},
    update,
};
use anyhow::{Context, Result, bail, ensure};
use std::{fs, io::Write};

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
            return lifecycle::stop(&p);
        }
        Command::Logs => {
            println!("{}", process::logs(&p)?);
            return Ok(());
        }
        Command::Core(Core::Version) => {
            println!("Mihomo {}", core::version(&p.core())?);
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
            return refresh(&p, state, id, true);
        }
        Command::Sub(Sub::Use { number: None }) => {
            let before = p.load()?;
            let rows = list(&before);
            ensure!(!rows.is_empty(), "run pctl sub add first");
            let Some(index) = cli::choose("Select a subscription", &rows)? else {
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
        Command::Select | Command::Auto | Command::Test => return nodes(&p, cmd),
        _ => {}
    }
    let _lock = p.lock()?;
    let mut s = p.load()?;
    match cmd {
        Command::Start => lifecycle::start(&p, &mut s),
        Command::Restart => {
            lifecycle::stop(&p)?;
            lifecycle::start(&p, &mut s)
        }
        Command::Status => lifecycle::status(&p, &s),
        Command::Sub(Sub::List) => {
            for item in list(&s) {
                println!("{item}");
            }
            if s.subscriptions.is_empty() {
                println!("No subscriptions yet");
            }
            Ok(())
        }
        Command::Sub(Sub::Use { number: Some(id) }) => switch(&p, s, id),
        Command::Sub(Sub::Update { number }) => {
            let id = number
                .or(s.active_id)
                .context("choose a subscription first")?;
            refresh(&p, s, id, true)
        }
        Command::Sub(Sub::Remove { number }) => activate::remove(&p, s, number),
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
                refresh(&p, s, id, true)
            } else {
                p.save(&s)
            }
        }
        Command::Geoip(action) => {
            if matches!(action, Geoip::Download) && geoip::available(&p.db()) {
                println!("GeoIP database is ready");
                return Ok(());
            }
            let data = geoip::fetch()?;
            if let Some(id) = s.active_id {
                activate::apply(&p, s, id, cached(&p, id)?, Some(&data))?;
            } else {
                atomic(&p.db(), &data)?;
            }
            println!("GeoIP database is ready");
            Ok(())
        }
        Command::Core(op) => {
            if let Some(exe) = core::prepare(&p, matches!(op, Core::Check))? {
                let live = process::running();
                if live {
                    lifecycle::stop(&p)?;
                }
                let result = download::replace(&p.core(), exe, || {
                    if live {
                        lifecycle::start(&p, &mut s)?;
                    }
                    Ok(())
                });
                if result.is_err() && live {
                    lifecycle::stop(&p)?;
                    lifecycle::start(&p, &mut p.load()?)
                        .context("failed to restart the previous core")?;
                }
                result?;
                println!("Mihomo installed");
            }
            Ok(())
        }
        Command::Update => update::run(&p),
        _ => unreachable!(),
    }
}

fn list(s: &State) -> Vec<String> {
    s.subscriptions
        .iter()
        .map(|sub| {
            format!(
                "{} {}  {}",
                if s.active_id == Some(sub.id) {
                    "*"
                } else {
                    " "
                },
                sub.id,
                subscription::host(&sub.url)
            )
        })
        .collect()
}

fn switch(p: &Paths, mut s: State, id: u64) -> Result<()> {
    if s.active_id == Some(id) {
        return Ok(());
    }
    s.active_id = Some(id);
    refresh(p, s, id, false)
}
fn refresh(p: &Paths, mut s: State, id: u64, force: bool) -> Result<()> {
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
    activate::apply(p, s, id, profile, None)?;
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

fn nodes(p: &Paths, cmd: Command) -> Result<()> {
    let mut s = p.load()?;
    let id = s.active()?;
    let data = fs::read(p.cache(id))?;
    let profile = Profile::parse(&data)?;
    let group = profile.main_group()?;
    let c = Controller::new(p)?;
    ensure!(process::running() && c.ready(), "run pctl start first");
    let old = c.current(&group.name)?;
    let ranked = node::rank(&group.proxies, |n| c.delay(n));
    let mut available = vec![];
    let mut choices = vec![];
    for (name, delay) in ranked {
        let mark = if name == old { "*" } else { " " };
        let label = match delay {
            Some(ms) => format!("{mark} {ms:>5} ms  {name}"),
            None => format!("{mark}   timeout   {name}"),
        };
        if matches!(cmd, Command::Test) || delay.is_none() {
            println!("{label}");
        }
        if delay.is_some() {
            available.push(name);
            choices.push(label);
        }
    }
    if matches!(cmd, Command::Test) {
        return Ok(());
    }
    ensure!(
        !available.is_empty(),
        "no reachable node, the current selection is unchanged"
    );
    let idx = if matches!(cmd, Command::Select) {
        let Some(idx) = cli::choose("Select a node", &choices)? else {
            return Ok(());
        };
        idx
    } else {
        0
    };
    let _lock = p.lock()?;
    ensure!(
        p.load()? == s && fs::read(p.cache(id))? == data && c.current(&group.name)? == old,
        "subscription or node changed, please choose again"
    );
    let index = s.index(id)?;
    s.subscriptions[index].selected = Some(available[idx].into());
    if let Err(err) = c
        .select(&group.name, available[idx])
        .and_then(|_| p.save(&s))
    {
        c.select(&group.name, &old)
            .context("failed to restore the previous node")?;
        return Err(err);
    }
    println!("Selected {}", choices[idx]);
    Ok(())
}
