use super::{cached, lifecycle, restore_node, validate};
use crate::{
    mihomo::{Controller, config, process},
    state::{Changes, Paths, State, private_dir},
    subscription::Profile,
};
use anyhow::{Context, Result};

// Use candidate state in memory. Persist it last, after the controller confirms the selection.
pub fn apply(
    p: &Paths,
    mut next: State,
    id: u64,
    profile: Profile,
    db: Option<&[u8]>,
) -> Result<()> {
    let active = next.active_id == Some(id);
    let live = active && process::running();
    let controller = Controller::new(p)?;
    let old = if live {
        let previous = p.load()?;
        let prior = cached(p, previous.active()?)?;
        let group = prior.main_group()?.name.clone();
        Some((group.clone(), controller.current(&group)?))
    } else {
        None
    };
    let mut changes = Changes::default();
    let mut touched = false;
    let result = (|| -> Result<()> {
        if let Some(data) = db {
            changes.write(p.db(), Some(data))?;
        }
        let data = config::render(p, &profile)?;
        validate(p, &data)?;
        let dir = p.dir.join("subscriptions");
        private_dir(&dir)?;
        changes.write(
            p.cache(id),
            Some(serde_yaml_ng::to_string(&profile)?.as_bytes()),
        )?;
        if active {
            changes.write(p.config(), Some(&data))?;
            if live {
                touched = true;
                if db.is_some() {
                    process::stop()?;
                    lifecycle::start_core(p)?;
                } else {
                    controller.reload(&p.config())?;
                }
                restore_node(&mut next, &profile, &controller)?;
                if db.is_some() {
                    crate::desktop::enable(p)?;
                }
            }
        }
        p.save(&next)
    })();
    if let Err(error) = result {
        let rollback = (|| -> Result<()> {
            changes.restore()?;
            if touched && let Some((group, node)) = old {
                if db.is_some() {
                    process::stop()?;
                    lifecycle::start_core(p)?;
                } else {
                    controller.reload(&p.config())?;
                }
                controller.select(&group, &node)?;
                if db.is_some() {
                    crate::desktop::enable(p)?;
                }
            }
            Ok(())
        })();
        if let Err(failure) = rollback {
            if live {
                let _ = lifecycle::stop(p);
            }
            return Err(error.context(format!("回滚失败，请检查状态：{failure}")));
        }
        return Err(error.context("未应用更改，已保留原状态"));
    }
    Ok(())
}

pub fn remove(p: &Paths, mut s: State, id: u64) -> Result<()> {
    let idx = s.index(id)?;
    let active = s.active_id == Some(id);
    anyhow::ensure!(!active || !process::running(), "请先切换订阅或停止 Mihomo");
    let mut changes = Changes::default();
    let result = (|| -> Result<()> {
        changes.write(p.cache(id), None)?;
        if active {
            changes.write(p.config(), None)?;
            s.active_id = None;
        }
        s.subscriptions.remove(idx);
        p.save(&s)
    })();
    if result.is_err() {
        changes.restore().context("删除回滚失败")?;
    }
    result
}
