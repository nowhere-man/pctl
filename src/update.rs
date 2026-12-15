use crate::{core::PLATFORM, download, state::Paths};
use anyhow::{Result, ensure};
use std::process::Command;

pub fn run(p: &Paths) -> Result<()> {
    let release = download::latest(download::PCTL)?;
    if release.tag_name == concat!("v", env!("CARGO_PKG_VERSION")) {
        println!("pctl is up to date");
        return Ok(());
    }
    let data = release.file(&format!("pctl-{PLATFORM}"))?;
    let file = download::binary(&p.bin, &data)?;
    let out = Command::new(&file).arg("version").output()?;
    ensure!(
        out.status.success()
            && String::from_utf8_lossy(&out.stdout).trim() == format!("pctl {}", release.tag_name),
        "downloaded pctl version mismatch"
    );
    file.persist(p.bin.join("pctl"))?;
    println!("Installed pctl {}", release.tag_name);
    Ok(())
}
