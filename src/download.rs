use anyhow::{Context, Result, ensure};
use reqwest::blocking::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{fs, io::Read, os::unix::fs::PermissionsExt, path::Path, time::Duration};
use tempfile::NamedTempFile;

pub const PCTL: &str = "nowhere-man/pctl";
pub const MIHOMO: &str = "MetaCubeX/mihomo";

#[derive(Deserialize)]
pub struct Release {
    pub tag_name: String,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}
fn client() -> Result<Client> {
    Ok(Client::builder()
        .user_agent(concat!("pctl/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(12))
        .timeout(Duration::from_secs(120))
        .https_only(true)
        .build()?)
}
pub fn latest(repo: &str) -> Result<Release> {
    let http = client()?;
    let response = http
        .get(format!(
            "https://api.github.com/repos/{repo}/releases/latest"
        ))
        .send()?;
    if matches!(response.status().as_u16(), 403 | 429) {
        let base = format!("https://github.com/{repo}/releases");
        let page = http
            .get(format!("{base}/latest"))
            .send()?
            .error_for_status()?;
        let tag = page
            .url()
            .as_str()
            .strip_prefix(&format!("{base}/tag/"))
            .filter(|s| {
                s.starts_with('v')
                    && s.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b".-_".contains(&c))
            })
            .context("cannot determine the latest release")?;
        let html = http
            .get(format!("{base}/expanded_assets/{tag}"))
            .send()?
            .error_for_status()?
            .text()?;
        return release_from_html(repo, tag, &html);
    }
    let release: Release = response.error_for_status()?.json()?;
    ensure!(
        release.tag_name.starts_with('v'),
        "unexpected upstream release tag"
    );
    Ok(release)
}
// GitHub's public release page also publishes a digest next to each download.
fn release_from_html(repo: &str, tag: &str, html: &str) -> Result<Release> {
    let prefix = format!("href=\"/{repo}/releases/download/{tag}/");
    let sha = regex::Regex::new(r"sha256:[0-9a-f]{64}")?;
    let assets = html
        .split(&prefix)
        .skip(1)
        .filter_map(|row| {
            let name = row.split('"').next()?;
            Some(Asset {
                name: name.into(),
                browser_download_url: format!(
                    "https://github.com/{repo}/releases/download/{tag}/{name}"
                ),
                digest: sha.find(row).map(|m| m.as_str().to_owned()),
            })
        })
        .collect();
    Ok(Release {
        tag_name: tag.into(),
        assets,
    })
}
impl Release {
    pub fn file(&self, name: &str) -> Result<Vec<u8>> {
        let asset = self
            .assets
            .iter()
            .find(|a| a.name == name)
            .with_context(|| format!("release asset {name} is missing"))?;
        let digest = asset
            .digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"))
            .context("release asset has no SHA-256 digest")?;
        get(&asset.browser_download_url, digest)
    }
}
pub fn get(url: &str, expected: &str) -> Result<Vec<u8>> {
    let mut data = vec![];
    client()?
        .get(url)
        .send()?
        .error_for_status()?
        .take(160 * 1024 * 1024)
        .read_to_end(&mut data)?;
    ensure!(
        format!("{:x}", Sha256::digest(&data)) == expected,
        "SHA-256 checksum mismatch"
    );
    Ok(data)
}

pub fn binary(dir: &Path, data: &[u8]) -> Result<tempfile::TempPath> {
    fs::create_dir_all(dir)?;
    let path = NamedTempFile::new_in(dir)?.into_temp_path();
    fs::write(&path, data)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    Ok(path)
}

// Keep a hard link until the replacement has passed its runtime checks.
pub fn replace(
    path: &Path,
    new: tempfile::TempPath,
    check: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let dir = tempfile::tempdir_in(path.parent().context("invalid binary path")?)?;
    let old = dir.path().join("old");
    if path.exists() {
        fs::hard_link(path, &old)?;
    }
    new.persist(path)?;
    if let Err(e) = check() {
        if old.exists() {
            fs::rename(old, path)?;
        } else {
            fs::remove_file(path)?;
        }
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn digest_is_bound_to_its_asset() {
        let hash = format!("sha256:{}", "f".repeat(64));
        let page = format!(
            r#"<a href="/org/app/releases/download/v1/x">x</a>
        <a href="/org/app/releases/download/v1/y">y</a>{hash}"#
        );
        let r = release_from_html("org/app", "v1", &page).unwrap();
        assert!(r.assets[0].digest.is_none());
        assert_eq!(r.assets[1].digest.as_ref(), Some(&hash));
    }
    #[test]
    fn failed_check_restores_binary() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("mihomo");
        fs::write(&dest, b"old").unwrap();
        assert!(
            replace(
                &dest,
                binary(dir.path(), b"new").unwrap(),
                || anyhow::bail!("bad")
            )
            .is_err()
        );
        assert_eq!(fs::read(dest).unwrap(), b"old");
    }
}
