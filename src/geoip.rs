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
        hash.split_whitespace()
            .next()
            .context("database checksum is missing")?,
    )?;
    maxminddb::Reader::from_source(&data[..])?;
    Ok(data)
}
pub fn available(path: &Path) -> bool {
    maxminddb::Reader::open_readfile(path).is_ok()
}

/// 内核自己下载的数据文件也算数，存在时不必跳过规则。
#[derive(Default)]
pub struct Geo {
    geoip: bool,
    geosite: bool,
    asn: bool,
}

impl Geo {
    pub fn detect(dir: &Path) -> Self {
        let has = |names: &[&str]| names.iter().any(|n| dir.join(n).is_file());
        Self {
            geoip: has(&["country.mmdb", "Country.mmdb", "geoip.metadb"]),
            geosite: has(&["GeoSite.dat", "geosite.dat"]),
            asn: has(&["ASN.mmdb", "asn.mmdb"]),
        }
    }
    fn ready(&self, kind: &str) -> Option<bool> {
        let geoip =
            |k: &str| k.eq_ignore_ascii_case("GEOIP") || k.eq_ignore_ascii_case("SRC-GEOIP");
        let geosite =
            |k: &str| k.eq_ignore_ascii_case("GEOSITE") || k.eq_ignore_ascii_case("SRC-GEOSITE");
        let asn =
            |k: &str| k.eq_ignore_ascii_case("IP-ASN") || k.eq_ignore_ascii_case("SRC-IP-ASN");
        if geoip(kind) {
            Some(self.geoip)
        } else if geosite(kind) {
            Some(self.geosite)
        } else if asn(kind) {
            Some(self.asn)
        } else {
            None
        }
    }
}

/// 缺少所需数据文件时必须跳过该规则，否则 `mihomo -t` 会自行联网下载。
pub fn needs_db(rule: &str, geo: &Geo) -> bool {
    rule.split(['(', ')']).any(|part| {
        let mut fields = part.split(',').map(str::trim);
        let Some(ready) = fields.next().and_then(|kind| geo.ready(kind)) else {
            return false;
        };
        !ready && !fields.next().is_some_and(|v| v.eq_ignore_ascii_case("LAN"))
    })
}

#[test]
fn skip_only_rules_whose_data_is_missing() {
    let none = Geo::default();
    assert!(needs_db("GEOIP,CN,DIRECT", &none));
    assert!(needs_db("AND,((GEOIP,CN),(NETWORK,TCP)),DIRECT", &none));
    assert!(needs_db("GEOSITE,cn,DIRECT", &none));
    assert!(needs_db("IP-ASN,13335,DIRECT", &none));
    assert!(!needs_db("GEOIP,LAN,DIRECT", &none));
    assert!(!needs_db("DOMAIN,geoip.org,PROXY", &none));

    let all = Geo {
        geoip: true,
        geosite: true,
        asn: true,
    };
    assert!(!needs_db("GEOIP,CN,DIRECT", &all));
    assert!(!needs_db("GEOSITE,cn,DIRECT", &all));
    assert!(!needs_db("IP-ASN,13335,DIRECT", &all));
}
