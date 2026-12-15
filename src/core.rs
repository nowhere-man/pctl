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
        .context("cannot read the Mihomo version, run pctl core install")?;
    ensure!(output.status.success(), "cannot run Mihomo");
    let text = String::from_utf8(output.stdout)?;
    parse_version(&text, PLATFORM)
}

fn parse_version(text: &str, platform: &str) -> Result<String> {
    let mut fields = text.split_whitespace();
    let tag = fields
        .find(|v| v.starts_with('v'))
        .context("unrecognized core version")?;
    let (os, arch) = platform.split_once('-').unwrap();
    ensure!(
        fields.next() == Some(os) && fields.next() == Some(arch),
        "this Mihomo build does not match the platform {platform}"
    );
    Ok(tag.to_owned())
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
        "Mihomo installed: {}, latest: {latest}",
        current.as_deref().unwrap_or("not installed")
    );
    if check_only || current.as_ref() == Some(latest) {
        return Ok(None);
    }
    let name = asset(PLATFORM, latest);
    println!("Downloading {name}");
    let compressed = release.file(&name)?;
    let mut data = vec![];
    flate2::read::GzDecoder::new(&compressed[..])
        .take(256 * 1024 * 1024)
        .read_to_end(&mut data)?;
    let exe = download::binary(&p.bin, &data)?;
    ensure!(
        &version(&exe)? == latest,
        "downloaded core version mismatch"
    );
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

#[test]
fn native_architecture_is_required_even_for_the_same_version() {
    let header = "Mihomo Meta v1.19.35 darwin arm64 with go";
    assert_eq!(parse_version(header, "darwin-arm64").unwrap(), "v1.19.35");
    assert!(parse_version(header, "linux-amd64").is_err());
    assert!(parse_version("Mihomo Meta v1.19.35 darwin amd64", "darwin-arm64").is_err());
}
