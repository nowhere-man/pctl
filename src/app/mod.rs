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
        Command::On | Command::Off => bail!("请先加载 pctl Shell 函数，重新打开 Bash 或 Zsh 终端"),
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
            state.next_id = id.checked_add(1).context("编号超出范围")?;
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
            ensure!(!rows.is_empty(), "请先执行 pctl sub add");
            let Some(index) = cli::choose("选择订阅", &rows)? else {
                return Ok(());
            };
            let _lock = p.lock()?;
            let state = p.load()?;
            ensure!(state == before, "订阅已变更，请重新选择");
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
                println!("尚未添加订阅");
            }
            Ok(())
        }
        Command::Sub(Sub::Use { number: Some(id) }) => switch(&p, s, id),
        Command::Sub(Sub::Update { number }) => {
            let id = number.or(s.active_id).context("请先选择订阅")?;
            refresh(&p, s, id, true)
        }
        Command::Sub(Sub::Remove { number }) => activate::remove(&p, s, number),
        Command::Filter(Filter::Show) => {
            println!("{}", s.filter);
            Ok(())
        }
        Command::Filter(action) => {
            s.filter = match action {
                Filter::Set { regex } => regex,
                _ => String::new(),
            };
            node::filter(&s.filter)?;
            if let Some(id) = s.active_id {
                refresh(&p, s, id, true)
            } else {
                p.save(&s)
            }
        }
        Command::Geoip(action) => {
            if matches!(action, Geoip::Download) && geoip::available(&p.db()) {
                println!("GeoIP 已安装");
                return Ok(());
            }
            let data = geoip::fetch()?;
            if let Some(id) = s.active_id {
                activate::apply(&p, s, id, cached(&p, id)?, Some(&data))?;
            } else {
                atomic(&p.db(), &data)?;
            }
            println!("GeoIP 已安装");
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
                    lifecycle::start(&p, &mut p.load()?).context("旧内核重启失败")?;
                }
                result?;
                println!("Mihomo 已安装");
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
        let profile = Profile::parse(&data)?.filtered(&node::filter(&s.filter)?)?;
        sub.applied_filter = s.filter.clone();
        profile
    } else {
        cached(p, id)?
    };
    let count = profile.main_group()?.proxies.len();
    activate::apply(p, s, id, profile, None)?;
    println!("订阅 {id} · {count} 个候选节点");
    Ok(())
}
fn cached(p: &Paths, id: u64) -> Result<Profile> {
    Profile::parse(&fs::read(p.cache(id)).context("读取缓存失败，请更新订阅")?)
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
            .context("没有可用节点")?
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
    ensure!(process::running() && c.ready(), "请先运行 pctl start");
    let old = c.current(&group.name)?;
    let ranked = node::rank(&group.proxies, |n| c.delay(n));
    let mut available = vec![];
    let mut choices = vec![];
    for (name, delay) in ranked {
        let mark = if name == old { "*" } else { " " };
        let label = match delay {
            Some(ms) => format!("{mark} {ms:>5} ms  {name}"),
            None => format!("{mark}    超时    {name}"),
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
    ensure!(!available.is_empty(), "没有可用节点，保留当前选择");
    let idx = if matches!(cmd, Command::Select) {
        let Some(idx) = cli::choose("选择节点", &choices)? else {
            return Ok(());
        };
        idx
    } else {
        0
    };
    let _lock = p.lock()?;
    ensure!(
        p.load()? == s && fs::read(p.cache(id))? == data && c.current(&group.name)? == old,
        "订阅或节点已变更，请重新选择"
    );
    let index = s.index(id)?;
    s.subscriptions[index].selected = Some(available[idx].into());
    if let Err(err) = c
        .select(&group.name, available[idx])
        .and_then(|_| p.save(&s))
    {
        c.select(&group.name, &old).context("恢复旧节点失败")?;
        return Err(err);
    }
    println!("已选择 {}", choices[idx]);
    Ok(())
}
