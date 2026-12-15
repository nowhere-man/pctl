use crate::state::Paths;
use anyhow::{Context, Result, ensure};
use std::{env::current_exe, os::unix::process::CommandExt, process::Command};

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

// Keep Mihomo as the service manager's main PID. Its log reader exits on EOF.
pub fn run_core(p: &Paths) -> Result<()> {
    let (reader, writer) = std::io::pipe()?;
    Command::new(current_exe()?)
        .arg("log-sink")
        .stdin(reader)
        .spawn()
        .context("cannot start the Mihomo log writer")?;
    let error = Command::new(p.core())
        .arg("-d")
        .arg(&p.dir)
        .arg("-f")
        .arg(p.config())
        .stdout(writer.try_clone()?)
        .stderr(writer)
        .exec();
    Err(error).context("cannot start Mihomo")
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
            "[Unit]\nDescription=pctl Mihomo\n[Service]\nType=exec\nUMask=0077\nUnsetEnvironment=http_proxy https_proxy all_proxy HTTP_PROXY HTTPS_PROXY ALL_PROXY\nExecStart={} run-core\nExecStopPost=-{} cleanup\n",
            quote(&current_exe()?),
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
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>Label</key><string>{LABEL}</string>
<key>ProgramArguments</key><array><string>{}</string><string>run-core</string></array>
<key>RunAtLoad</key><true/>
<key>Umask</key><integer>63</integer>
</dict></plist>"#,
            xml(&current_exe()?)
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
}
