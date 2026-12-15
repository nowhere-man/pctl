use crate::{geoip, state::Paths, subscription::Profile};
use anyhow::{Context, Result, ensure};
use std::{path::Path, process::Command};

pub fn render(p: &Paths, profile: &Profile) -> Result<Vec<u8>> {
    let geo = geoip::Geo::detect(&p.dir);
    let rules: Vec<_> = profile
        .rules
        .iter()
        .filter(|r| !geoip::needs_db(r, &geo))
        .collect();
    render_with_rules(p, profile, &rules)
}

pub fn cache(p: &Paths, profile: &Profile) -> Result<Vec<u8>> {
    render_with_rules(p, profile, &profile.rules)
}

fn render_with_rules(
    p: &Paths,
    profile: &Profile,
    rules: &[impl serde::Serialize],
) -> Result<Vec<u8>> {
    let mut doc = format!(
        "mode: rule\nallow-lan: false\nbind-address: 127.0.0.1\nmixed-port: 7890\nexternal-controller-unix: {}\ntun:\n  enable: false\ndns:\n  enable: false\nprofile:\n  store-selected: false\ngeodata-mode: false\ngeo-auto-update: false\nipv6: false\nunified-delay: true\ntcp-concurrent: true\nlog-level: error\nproxies:\n",
        serde_yaml_ng::to_string(&p.socket.to_string_lossy())?.trim()
    );
    for proxy in &profile.proxies {
        doc.push_str(&indent(&proxy.yaml));
    }
    doc.push_str("proxy-groups:\n");
    doc.push_str(&indent(&serde_yaml_ng::to_string(&profile.groups)?));
    if let Some(providers) = profile.providers() {
        doc.push_str("rule-providers:\n");
        doc.push_str(&indent(&serde_yaml_ng::to_string(providers)?));
    }
    doc.push_str("rules:\n");
    doc.push_str(&indent(&serde_yaml_ng::to_string(rules)?));
    Ok(doc.into_bytes())
}

// 子文档整体缩进，保留内部相对缩进。
fn indent(text: &str) -> String {
    text.lines()
        .map(|line| format!("  {line}\n"))
        .collect::<String>()
}

pub fn validate(p: &Paths, exe: &Path, file: &Path) -> Result<()> {
    let out = Command::new(exe)
        .arg("-t")
        .arg("-d")
        .arg(&p.dir)
        .arg("-f")
        .arg(file)
        .output()
        .context("cannot run Mihomo, run pctl core install first")?;
    ensure!(
        out.status.success(),
        "Mihomo rejected the config, check the subscription, groups and rule targets"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Paths;

    fn paths(dir: &Path) -> Paths {
        Paths {
            dir: dir.to_path_buf(),
            bin: dir.join("bin"),
            socket: dir.join("mihomo.sock"),
        }
    }

    #[test]
    fn rendered_config_keeps_proxy_text_and_providers() {
        let doc = "proxies:
  - {name: A, type: trojan, server: a, port: 1, password: 1e5}
proxy-groups:
  - {name: Main, type: select, proxies: [A]}
rule-providers:
  ads: {type: http, behavior: domain, url: 'https://e/ads.yaml', path: ./ads.yaml, interval: 86400}
rules:
  - RULE-SET,ads,REJECT
  - GEOIP,CN,DIRECT
  - MATCH,Main
";
        let dir = tempfile::tempdir().unwrap();
        let profile = Profile::parse(doc.as_bytes())
            .unwrap()
            .filtered(&crate::node::Filter::parse("").unwrap())
            .unwrap();
        let text = String::from_utf8(render(&paths(dir.path()), &profile).unwrap()).unwrap();
        assert!(text.contains("password: 1e5"));
        assert!(text.contains("rule-providers:"));
        assert!(text.contains("RULE-SET,ads,REJECT"));
        assert!(!text.contains("GEOIP,CN"));
        assert!(text.contains("mixed-port: 7890") && text.contains("enable: false"));

        // 缺库时缓存仍保留规则，再次渲染时可以原位恢复。
        let paths = paths(dir.path());
        let again = Profile::parse(&cache(&paths, &profile).unwrap()).unwrap();
        assert_eq!(again.rules, profile.rules);
        std::fs::write(paths.db(), []).unwrap();
        let restored = Profile::parse(&render(&paths, &again).unwrap()).unwrap();
        assert_eq!(restored.rules, profile.rules);
        assert_eq!(again.proxies[0].yaml, profile.proxies[0].yaml);
    }
}
