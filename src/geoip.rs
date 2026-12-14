use crate::download;
use anyhow::{Context, Result};
use std::path::Path;

const URL: &str =
    "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/country.mmdb";

pub fn fetch() -> Result<Vec<u8>> {
    let hash = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()?
        .get(format!("{URL}.sha256sum"))
        .send()?
        .error_for_status()?
        .text()?;
    let data = download::get(
        URL,
        hash.split_whitespace().next().context("缺少数据库摘要")?,
    )?;
    maxminddb::Reader::from_source(&data[..])?;
    Ok(data)
}
pub fn available(path: &Path) -> bool {
    maxminddb::Reader::open_readfile(path).is_ok()
}
pub fn needs_db(rule: &str) -> bool {
    let upper = rule.to_ascii_uppercase().replace(' ', "");
    upper.split(['(', ')']).any(|part| {
        let mut parts = part.split(',');
        matches!(parts.next(), Some("GEOIP" | "SRC-GEOIP")) && parts.next() != Some("LAN")
    })
}
#[test]
fn skip_only_country_rules() {
    assert!(needs_db("GEOIP,CN,DIRECT"));
    assert!(needs_db("AND,((GEOIP,CN),(NETWORK,TCP)),DIRECT"));
    assert!(!needs_db("GEOIP,LAN,DIRECT"));
    assert!(!needs_db("DOMAIN,geoip.org,PROXY"));
}
