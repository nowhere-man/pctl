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

pub fn check(p: &Paths, install: bool) -> Result<(String, Option<download::Release>)> {
    let current = if p.core().is_file() {
        match version(&p.core()) {
            Ok(tag) => Some(tag),
            Err(_) if install => None,
            Err(err) => return Err(err),
        }
    } else {
        None
    };
    let release = download::latest(download::MIHOMO)?;
    let (message, needed) = compare(current.as_deref(), &release.tag_name)?;
    Ok((message, needed.then_some(release)))
}

fn compare(current: Option<&str>, latest: &str) -> Result<(String, bool)> {
    let parse = |tag: &str| semver::Version::parse(tag.trim_start_matches('v'));
    let upstream = parse(latest).context("unrecognized upstream Mihomo version")?;
    let Some(local) = current else {
        return Ok((format!("Mihomo is not installed. Latest: {latest}"), true));
    };
    let ordering = parse(local)?.cmp_precedence(&upstream);
    if ordering.is_eq() {
        return Ok((format!("Mihomo {local} is already up-to-date"), false));
    }
    let status = if ordering.is_lt() {
        "update available"
    } else {
        "local version is newer"
    };
    Ok((
        format!("Mihomo {status}\nInstalled  {local}\nLatest     {latest}"),
        ordering.is_lt(),
    ))
}

pub fn prepare(p: &Paths, release: &download::Release) -> Result<tempfile::TempPath> {
    let latest = &release.tag_name;
    let name = asset(PLATFORM, latest);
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
    Ok(exe)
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

#[test]
fn compare_stable_versions_without_downgrading() {
    assert!(compare(None, "v1.19.10").unwrap().1);
    let (message, needed) = compare(Some("v1.19.10"), "v1.19.10").unwrap();
    assert!(!needed && message.contains("already up-to-date"));
    let (message, needed) = compare(Some("v1.19.9"), "v1.19.10").unwrap();
    assert!(needed && message.contains("v1.19.9") && message.contains("v1.19.10"));
    assert!(!compare(Some("v1.20.0"), "v1.19.10").unwrap().1);
    assert!(compare(Some("v1.19.10-rc.1"), "v1.19.10").unwrap().1);
}
