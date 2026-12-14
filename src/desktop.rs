use crate::state::Paths;
use anyhow::{Result, ensure};

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use crate::mihomo::process::checked;
    use std::process::Command;
    fn setting(action: &str, key: &str, value: Option<&str>) -> Result<String> {
        let (suffix, key) = key.rsplit_once('.').unwrap_or(("", key));
        let schema = if suffix.is_empty() {
            "org.gnome.system.proxy".to_string()
        } else {
            format!("org.gnome.system.proxy.{suffix}")
        };
        let mut cmd = Command::new("gsettings");
        cmd.args([action, &schema, key]);
        if let Some(v) = value {
            cmd.arg(v);
        }
        checked(&mut cmd)
    }
    fn get(key: &str) -> Result<String> {
        setting("get", key, None)
    }
    fn set(key: &str, value: &str) -> Result<()> {
        setting("set", key, Some(value))?;
        ensure!(get(key)? == value, "GNOME 代理设置未生效");
        Ok(())
    }
    const KEYS: [(&str, &str); 5] = [
        ("http.host", "'127.0.0.1'"),
        ("http.port", "7890"),
        ("https.host", "'127.0.0.1'"),
        ("https.port", "7890"),
        ("mode", "'manual'"),
    ];
    pub fn status(_: &Paths) -> Result<&'static str> {
        let mode = get("mode")?;
        if mode == "'none'" {
            return Ok("关闭");
        }
        for (k, v) in KEYS {
            if get(k)? != v {
                return Ok("其他代理");
            }
        }
        Ok("pctl")
    }
    pub fn enable(_: &Paths) -> Result<()> {
        let mut old = vec![];
        for (key, value) in KEYS {
            let action = get(key).and_then(|prev| {
                old.push((key, prev));
                set(key, value)
            });
            if let Err(e) = action {
                for (key, prev) in old.into_iter().rev() {
                    let _ = set(key, &prev);
                }
                return Err(e);
            }
        }
        Ok(())
    }
    pub fn disable(p: &Paths) -> Result<()> {
        if status(p)? == "pctl" {
            set("mode", "'none'")?;
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use crate::{mihomo::process::checked, state::atomic};
    use anyhow::Context;
    use std::{fs, process::Command};

    fn network(args: &[&str]) -> Result<String> {
        let result = checked(Command::new("networksetup").args(args))?;
        ensure!(
            !result.contains("** Error") && !result.contains("administrator privileges"),
            "networksetup 操作失败，请检查网络设置权限"
        );
        Ok(result)
    }
    fn current_service() -> Result<String> {
        let route = checked(Command::new("route").args(["-n", "get", "default"]))?;
        let interface = route
            .lines()
            .find_map(|s| s.trim().strip_prefix("interface: "))
            .context("找不到默认网络接口")?;
        let services = network(&["-listnetworkserviceorder"])?;
        let mut name = None;
        for line in services.lines() {
            if line.contains(&format!("Device: {interface})")) {
                return name.context("找不到网络服务");
            }
            name = line.split_once(") ").map(|(_, s)| s.to_owned());
        }
        anyhow::bail!("默认接口没有对应的 macOS 网络服务")
    }
    fn service(p: &Paths) -> Result<String> {
        match fs::read_to_string(p.dir.join("proxy-service")) {
            Ok(s) => Ok(s),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => current_service(),
            Err(e) => Err(e.into()),
        }
    }
    const PROTOCOLS: [&str; 2] = ["webproxy", "securewebproxy"];
    fn state(s: &str, protocol: &str) -> Result<&'static str> {
        let out = network(&[&format!("-get{protocol}"), s])?;
        if out.lines().any(|l| l == "Enabled: No") {
            return Ok("关闭");
        }
        ensure!(
            out.lines().any(|l| l == "Enabled: Yes"),
            "无法读取 macOS 代理设置"
        );
        Ok(
            if out.lines().any(|l| l == "Server: 127.0.0.1")
                && out.lines().any(|l| l == "Port: 7890")
            {
                "pctl"
            } else {
                "其他代理"
            },
        )
    }
    pub fn status(p: &Paths) -> Result<&'static str> {
        let s = service(p)?;
        let a = state(&s, PROTOCOLS[0])?;
        let b = state(&s, PROTOCOLS[1])?;
        Ok(if a == b { a } else { "部分开启" })
    }
    pub fn enable(p: &Paths) -> Result<()> {
        let s = current_service()?;
        if p.dir.join("proxy-service").exists() && service(p)? != s {
            disable(p)?;
        }
        atomic(&p.dir.join("proxy-service"), s.as_bytes())?;
        for proto in PROTOCOLS {
            let configured = network(&[&format!("-set{proto}"), &s, "127.0.0.1", "7890"])
                .and_then(|_| network(&[&format!("-set{proto}state"), &s, "on"]))
                .and_then(|_| state(&s, proto));
            if !matches!(configured, Ok("pctl")) {
                let _ = disable(p);
                anyhow::bail!("无法设置 macOS 系统代理，请检查网络设置权限")
            }
        }
        Ok(())
    }
    pub fn disable(p: &Paths) -> Result<()> {
        let file = p.dir.join("proxy-service");
        if !file.exists() {
            return Ok(());
        }
        let s = service(p)?;
        for proto in PROTOCOLS {
            if state(&s, proto)? == "pctl" {
                network(&[&format!("-set{proto}state"), &s, "off"])?;
                ensure!(state(&s, proto)? == "关闭", "macOS 代理关闭失败");
            }
        }
        fs::remove_file(file)?;
        Ok(())
    }
}
pub use platform::{disable, enable, status};
