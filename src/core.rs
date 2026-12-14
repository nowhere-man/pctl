use crate::{download, mihomo::config, state::Paths};
use anyhow::{Context, Result, ensure};
use std::{io::Read, path::Path, process::Command};

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub const PLATFORM: &str = "linux-amd64";
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub const PLATFORM: &str = "darwin-arm64";

pub fn version(path: &Path) -> Result<String> {
    let output = Command::new(path)
        .arg("-v")
        .output()
        .context("无法读取 Mihomo 版本，请运行 pctl core install")?;
    ensure!(output.status.success(), "无法执行 Mihomo");
    let text = String::from_utf8(output.stdout)?;
    text.split_whitespace()
        .find(|v| v.starts_with('v'))
        .map(String::from)
        .context("无效的内核版本")
}

fn asset(platform: &str, tag: &str) -> String {
    match platform {
        "linux-amd64" => format!("mihomo-linux-amd64-v1-{tag}.gz"),
        "darwin-arm64" => format!("mihomo-darwin-arm64-{tag}.gz"),
        _ => unreachable!(),
    }
}
pub fn prepare(p: &Paths, check_only: bool) -> Result<Option<tempfile::TempPath>> {
    let release = download::latest(download::MIHOMO)?;
    let latest = &release.tag_name;
    let current = if p.core().is_file() {
        version(&p.core()).ok()
    } else {
        None
    };
    println!(
        "Mihomo 当前 {}，最新 {latest}",
        current.as_deref().unwrap_or("未安装或无法识别")
    );
    if check_only || current.as_ref() == Some(latest) {
        return Ok(None);
    }
    let name = asset(PLATFORM, latest);
    println!("下载 {name}");
    let compressed = release.file(&name)?;
    let mut data = vec![];
    flate2::read::GzDecoder::new(&compressed[..])
        .take(256 * 1024 * 1024)
        .read_to_end(&mut data)?;
    let exe = download::binary(&p.bin, &data)?;
    ensure!(&version(&exe)? == latest, "内核版本不匹配");
    if p.config().exists() {
        config::validate(p, &exe, &p.config())?;
    }
    Ok(Some(exe))
}

#[test]
fn platform_assets() {
    assert_eq!(
        asset("linux-amd64", "v1.19.35"),
        "mihomo-linux-amd64-v1-v1.19.35.gz"
    );
    assert_eq!(
        asset("darwin-arm64", "v1.19.35"),
        "mihomo-darwin-arm64-v1.19.35.gz"
    );
}
