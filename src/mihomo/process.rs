use crate::state::Paths;
use anyhow::{Context, Result, ensure};
use regex::Regex;
use std::process::Command;

pub fn checked(cmd: &mut Command) -> Result<String> {
    let output = cmd
        .output()
        .with_context(|| format!("cannot run {:?}", cmd.get_program()))?;
    ensure!(
        output.status.success(),
        "{:?} failed ({})",
        cmd.get_program(),
        output.status
    );
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
pub fn logs(p: &Paths) -> Result<String> {
    let text = platform::read_logs(p)?;
    let private =
        Regex::new(r"(?i)(https?://|token[=:]|password[=:]|secret[=:]|authorization:|://).*")?;
    Ok(text
        .lines()
        .map(|line| private.replace_all(line, "[redacted]").into_owned())
        .collect::<Vec<_>>()
        .join("\n"))
}
pub use platform::{running, start, stop};

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use crate::state::atomic;
    use std::{env, fs};
    const UNIT: &str = "pctl-mihomo.service";
    fn systemctl() -> Command {
        let mut cmd = Command::new("systemctl");
        cmd.arg("--user");
        cmd
    }
    pub fn running() -> bool {
        checked(systemctl().args(["is-active", UNIT])).is_ok()
    }
    fn quote(path: &std::path::Path) -> String {
        format!(
            "\"{}\"",
            path.display()
                .to_string()
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('%', "%%")
                .replace('$', "$$")
        )
    }
    pub fn start(p: &Paths) -> Result<()> {
        let dir = std::path::PathBuf::from(
            env::var_os("XDG_RUNTIME_DIR")
                .context("XDG_RUNTIME_DIR is not set, check the systemd user session")?,
        )
        .join("systemd/user");
        fs::create_dir_all(&dir)?;
        let unit = format!(
            "[Unit]\nDescription=pctl Mihomo\n[Service]\nType=exec\nUMask=0077\nUnsetEnvironment=http_proxy https_proxy all_proxy HTTP_PROXY HTTPS_PROXY ALL_PROXY\nExecStart={} -d {} -f {}\nExecStopPost=-{} cleanup\n",
            quote(&p.core()),
            quote(&p.dir),
            quote(&p.config()),
            quote(&p.bin.join("pctl"))
        );
        atomic(&dir.join(UNIT), unit.as_bytes())?;
        checked(systemctl().arg("daemon-reload"))?;
        checked(systemctl().args(["start", UNIT]))?;
        Ok(())
    }
    pub fn stop() -> Result<()> {
        if running() {
            checked(systemctl().args(["stop", UNIT]))?;
        }
        Ok(())
    }
    pub fn read_logs(_: &Paths) -> Result<String> {
        checked(Command::new("journalctl").args([
            "--user",
            "-u",
            UNIT,
            "-n",
            "100",
            "--no-pager",
            "-o",
            "cat",
        ]))
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use crate::state::atomic;
    const LABEL: &str = "io.github.nowhere-man.pctl.mihomo";
    fn domain() -> Result<String> {
        Ok(format!("gui/{}", checked(Command::new("id").arg("-u"))?))
    }
    fn target() -> Result<String> {
        Ok(format!("{}/{LABEL}", domain()?))
    }
    pub fn running() -> bool {
        target()
            .and_then(|t| checked(Command::new("launchctl").args(["print", &t])))
            .is_ok_and(|s| s.lines().any(|l| l.trim() == "state = running"))
    }
    fn xml(p: &std::path::Path) -> String {
        p.to_string_lossy()
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }
    pub fn start(p: &Paths) -> Result<()> {
        stop()?;
        let file = p.dir.join("mihomo.plist");
        let log = xml(&p.dir.join("mihomo.log"));
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>Label</key><string>{LABEL}</string>
<key>ProgramArguments</key><array><string>{}</string><string>-d</string><string>{}</string><string>-f</string><string>{}</string></array>
<key>RunAtLoad</key><true/>
<key>StandardOutPath</key><string>{log}</string>
<key>StandardErrorPath</key><string>{log}</string>
<key>Umask</key><integer>63</integer>
</dict></plist>"#,
            xml(&p.core()),
            xml(&p.dir),
            xml(&p.config())
        );
        atomic(&file, plist.as_bytes())?;
        checked(
            Command::new("launchctl")
                .args(["bootstrap", &domain()?])
                .arg(file),
        )
        .context("log in to a macOS graphical session first")?;
        Ok(())
    }
    pub fn stop() -> Result<()> {
        let t = target()?;
        if checked(Command::new("launchctl").args(["print", &t])).is_ok() {
            checked(Command::new("launchctl").args(["bootout", &t]))?;
            // bootout can return while launchd is still retiring the previous job.
            for _ in 0..50 {
                if checked(Command::new("launchctl").args(["print", &t])).is_err() {
                    return Ok(());
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            anyhow::bail!("timed out waiting for the previous Mihomo instance to exit");
        }
        Ok(())
    }
    pub fn read_logs(p: &Paths) -> Result<String> {
        checked(
            Command::new("tail")
                .args(["-n", "100"])
                .arg(p.dir.join("mihomo.log")),
        )
    }
}
