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
    let release: Release = client()?
        .get(format!(
            "https://api.github.com/repos/{repo}/releases/latest"
        ))
        .send()?
        .error_for_status()?
        .json()?;
    ensure!(release.tag_name.starts_with('v'), "上游版本格式无效");
    Ok(release)
}
impl Release {
    pub fn file(&self, name: &str) -> Result<Vec<u8>> {
        let asset = self
            .assets
            .iter()
            .find(|a| a.name == name)
            .with_context(|| format!("发布中缺少 {name}"))?;
        let digest = asset
            .digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"))
            .context("发布文件缺少 SHA-256")?;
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
        "SHA-256 校验失败"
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
    let dir = tempfile::tempdir_in(path.parent().context("无效的二进制路径")?)?;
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
