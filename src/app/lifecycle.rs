use super::restore_node;
use crate::{
    desktop,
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
    let live = process::running();
    println!(
        "Mihomo  {}\n系统代理  {}\n代理地址  127.0.0.1:7890",
        if live { "运行中" } else { "停止" },
        desktop::status(p).unwrap_or("不可访问")
    );
    if let Ok(sub) = s.current() {
        println!("订阅  {}  {}", sub.id, crate::subscription::host(&sub.url));
        if live {
            let profile = super::cached(p, sub.id)?;
            let group = profile.main_group()?;
            println!(
                "主策略组  {}\n节点  {}",
                group.name,
                Controller::new(p)?.current(&group.name)?
            );
        } else {
            println!("节点  未生效");
        }
    } else {
        println!("未选择订阅");
    }
    Ok(())
}

pub fn start(p: &Paths, s: &mut State) -> Result<()> {
    let sub = s.current()?;
    let profile = super::cached(p, sub.id)?;
    let client = Controller::new(p)?;
    if process::running() {
        ensure!(client.ready(), "Mihomo 控制接口未就绪");
    } else {
        let config = config::render(p, &profile)?;
        super::validate(p, &config)?;
        atomic(&p.config(), &config)?;
        start_core(p)?;
        if let Err(error) = restore_node(s, &profile, &client).and_then(|_| p.save(s)) {
            stop(p).context("启动失败，无法清理实例")?;
            return Err(error);
        }
    }
    desktop::enable(p).context("Mihomo 已运行，系统代理设置失败，可用 pctl on 启用终端代理")?;
    println!("Mihomo 已启动，系统代理已开启");
    Ok(())
}

pub fn start_core(p: &Paths) -> Result<()> {
    let addr = SocketAddr::from(([127, 0, 0, 1], 7890));
    ensure!(
        TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_err(),
        "本机 7890 端口已被占用"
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
    bail!("内核未就绪，请运行 pctl logs")
}

pub fn stop(p: &Paths) -> Result<()> {
    let desktop = desktop::disable(p);
    process::stop()?;
    desktop.context("内核已停止，无法关闭系统代理，请重试 pctl stop")?;
    println!("Mihomo 已停止");
    Ok(())
}
