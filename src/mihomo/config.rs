use crate::{geoip, state::Paths, subscription::Profile};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{path::Path, process::Command};

pub fn render(p: &Paths, profile: &Profile) -> Result<Vec<u8>> {
    let mut data = serde_json::to_value(profile)?;
    if !geoip::available(&p.db()) {
        data["rules"]
            .as_array_mut()
            .unwrap()
            .retain(|r| !geoip::needs_db(r.as_str().unwrap()));
    }
    let options = json!({
        "mode":"rule","allow-lan":false,"bind-address":"127.0.0.1","mixed-port":7890,
        "external-controller-unix":p.socket,"tun":{"enable":false},"dns":{"enable":false},
        "profile":{"store-selected":false},"geodata-mode":false,"geo-auto-update":false,"log-level":"warning"
    });
    data.as_object_mut()
        .unwrap()
        .extend(options.as_object().unwrap().clone());
    Ok(serde_yaml_ng::to_string(&data)?.into_bytes())
}

pub fn validate(p: &Paths, exe: &Path, file: &Path) -> Result<()> {
    let out = Command::new(exe)
        .arg("-t")
        .arg("-d")
        .arg(&p.dir)
        .arg("-f")
        .arg(file)
        .output()
        .context("无法执行 Mihomo，请先运行 pctl core install")?;
    ensure!(
        out.status.success(),
        "Mihomo 配置验证失败，请检查订阅、策略组和规则引用"
    );
    Ok(())
}
