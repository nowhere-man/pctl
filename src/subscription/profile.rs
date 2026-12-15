use crate::node::Filter;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_yaml_ng::{Mapping, Value};
use std::collections::HashSet;

const FORMAT: &str =
    "expected a Clash/Mihomo YAML subscription with proxies, proxy-groups and rules";
const BUILTIN: [&str; 6] = [
    "DIRECT",
    "REJECT",
    "REJECT-DROP",
    "PASS",
    "COMPATIBLE",
    "GLOBAL",
];

/// 节点保留订阅原文：经过类型化解析再序列化会把 `1e5`、`0x1F` 这类密码改成别的值。
#[derive(Debug, Clone)]
pub struct Proxy {
    pub name: String,
    /// 节点类型，用于 `type=` 过滤；不参与渲染。
    pub kind: String,
    pub yaml: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Group {
    pub name: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proxies: Vec<String>,
    /// 保留 `include-all`、`icon` 等未识别字段，丢弃它们会让内核拒绝配置。
    #[serde(flatten)]
    extra: Mapping,
}

impl Group {
    fn flag(&self, key: &str) -> bool {
        self.extra.contains_key(Value::from(key))
    }
}

#[derive(Debug)]
pub struct Profile {
    pub proxies: Vec<Proxy>,
    pub groups: Vec<Group>,
    pub rules: Vec<String>,
    providers: Option<Value>,
    main: String,
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && !name.chars().any(char::is_control) && !matches!(name, "." | "..")
}

impl Profile {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let doc = std::str::from_utf8(data).context(FORMAT)?;
        let proxies = proxy_blocks(doc).context(FORMAT)?;
        let groups: Vec<Group> = yaml_section(doc, "proxy-groups").context(FORMAT)?;
        let rules: Vec<String> = yaml_section(doc, "rules").context(FORMAT)?;
        let providers: Option<Value> = yaml_section(doc, "rule-providers");
        let (kind, target) = rules
            .last()
            .and_then(|v| v.split_once(','))
            .context("the last rule must be MATCH")?;
        ensure!(
            kind.trim().eq_ignore_ascii_case("MATCH"),
            "the last rule must be MATCH"
        );
        let main = target.trim().to_owned();
        ensure!(
            groups.iter().any(|g| g.name == main && g.kind == "select"),
            "MATCH must point at a select group"
        );
        let profile = Self {
            proxies,
            groups,
            rules,
            providers,
            main,
        };
        profile.check_providers()?;
        Ok(profile)
    }

    pub fn main_group(&self) -> Result<&Group> {
        self.groups
            .iter()
            .find(|g| g.name == self.main)
            .context("the main group was removed")
    }

    pub fn providers(&self) -> Option<&Value> {
        self.providers.as_ref()
    }

    fn check_providers(&self) -> Result<()> {
        for rule in &self.rules {
            let Some(rest) = rule.trim().strip_prefix("RULE-SET,") else {
                continue;
            };
            let name = rest.split(',').next().unwrap_or_default().trim();
            ensure!(
                self.providers
                    .as_ref()
                    .is_some_and(|p| p.get(name).is_some()),
                "rule-provider {name} is missing"
            );
        }
        Ok(())
    }

    /// 组引用递归展开成具体节点，`include-all` 展开成全部保留的节点。
    fn expand(&self, name: &str, seen: &mut HashSet<String>) -> Vec<String> {
        let Some(group) = self.groups.iter().find(|g| g.name == name) else {
            return vec![name.to_owned()];
        };
        if !seen.insert(name.to_owned()) {
            return vec![];
        }
        if group.flag("include-all") {
            return self.proxies.iter().map(|p| p.name.clone()).collect();
        }
        group
            .proxies
            .iter()
            .flat_map(|m| self.expand(m, seen))
            .collect()
    }

    pub fn filtered(mut self, filter: &Filter) -> Result<Self> {
        let mut known: HashSet<String> = BUILTIN.iter().map(|s| s.to_string()).collect();
        let mut nodes = HashSet::new();
        for proxy in &self.proxies {
            ensure!(
                valid_name(&proxy.name) && known.insert(proxy.name.clone()),
                "invalid or duplicate node name"
            );
            if filter.matches(&proxy.name, &proxy.kind) {
                nodes.insert(proxy.name.clone());
            }
        }
        self.proxies.retain(|p| nodes.contains(&p.name));
        for g in &self.groups {
            ensure!(
                valid_name(&g.name) && known.insert(g.name.clone()),
                "invalid or duplicate group name"
            );
        }
        for g in &self.groups {
            ensure!(!g.flag("use"), "proxy-providers are not supported");
            ensure!(
                matches!(
                    g.kind.as_str(),
                    "select" | "url-test" | "fallback" | "load-balance"
                ),
                "unsupported group type {}",
                g.kind
            );
            ensure!(
                g.proxies.iter().all(|p| known.contains(p)),
                "group {} references an unknown node",
                g.name
            );
        }
        // 主组只在移除自动测速组之前展开，否则展开不到它们携带的节点。
        let main = self.main.clone();
        let mut members: Vec<String> = vec![];
        for name in self.expand(&main, &mut HashSet::new()) {
            if nodes.contains(&name) && !members.contains(&name) {
                members.push(name);
            }
        }
        ensure!(!members.is_empty(), "the main group has no matching node");

        // 自动测速组会与 pctl 的选择互相覆盖，一律移除。
        self.groups.retain(|g| g.kind == "select");
        let index = self
            .groups
            .iter()
            .position(|g| g.name == main)
            .context("MATCH must point at a select group")?;
        self.groups[index].proxies = members;

        // 其他组只保留仍然存在的成员。变空的组整体移除，引用它的规则改指主组。
        let mut alive = vec![true; self.groups.len()];
        loop {
            let keep: HashSet<String> = self
                .groups
                .iter()
                .zip(&alive)
                .filter(|(_, a)| **a)
                .map(|(g, _)| g.name.clone())
                .chain(nodes.iter().cloned())
                .chain(BUILTIN.iter().map(|s| s.to_string()))
                .collect();
            let mut dropped = false;
            for (i, g) in self.groups.iter_mut().enumerate() {
                if !alive[i] || g.name == main || g.flag("include-all") {
                    continue;
                }
                g.proxies.retain(|n| keep.contains(n));
                if g.proxies.is_empty() {
                    alive[i] = false;
                    dropped = true;
                }
            }
            if !dropped {
                break;
            }
        }
        let mut i = 0;
        self.groups.retain(|_| {
            i += 1;
            alive[i - 1]
        });

        let targets: HashSet<String> = self
            .groups
            .iter()
            .map(|g| g.name.clone())
            .chain(nodes.iter().cloned())
            .chain(BUILTIN.iter().map(|s| s.to_string()))
            .collect();
        for rule in &mut self.rules {
            if rule_target(rule).is_some_and(|t| !targets.contains(t)) {
                *rule = retarget(rule, &main);
            }
        }
        Ok(self)
    }
}

fn target_index(parts: &[&str]) -> Option<usize> {
    match parts.first()?.trim() {
        "MATCH" => Some(1),
        "AND" | "OR" | "NOT" => Some(parts.len() - 1),
        _ => (parts.len() >= 3).then_some(2),
    }
}

fn rule_target(rule: &str) -> Option<&str> {
    let parts: Vec<&str> = rule.split(',').collect();
    parts.get(target_index(&parts)?).map(|s| s.trim())
}

fn retarget(rule: &str, main: &str) -> String {
    let mut parts: Vec<&str> = rule.split(',').collect();
    if let Some(i) = target_index(&parts) {
        parts[i] = main;
    }
    parts.join(",")
}

/// 顶层键的正文行，遇到下一个顶层键结束。单行写法 `key: [...]` 原样返回该行。
fn section<'a>(doc: &'a str, key: &str) -> Option<Vec<&'a str>> {
    let head = format!("{key}:");
    let mut lines = doc.lines();
    let first = lines.by_ref().find(|l| l.starts_with(head.as_str()))?;
    let inline = first[head.len()..].trim();
    if !inline.is_empty() && !inline.starts_with('#') {
        return Some(vec![inline]);
    }
    let mut body = vec![];
    for line in lines {
        // 序列项可以顶格写，只有顶格的映射键才结束本节。
        if !line.trim().is_empty() && !line.starts_with([' ', '\t']) && !line.starts_with("- ") {
            break;
        }
        body.push(line);
    }
    while body.last().is_some_and(|l| l.trim().is_empty()) {
        body.pop();
    }
    Some(body)
}

fn body_text(body: &[&str]) -> String {
    let indent = body
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    body.iter()
        .map(|l| if l.len() >= indent { &l[indent..] } else { "" })
        .collect::<Vec<_>>()
        .join("\n")
}

fn yaml_section<T: DeserializeOwned>(doc: &str, key: &str) -> Option<T> {
    serde_yaml_ng::from_str(&body_text(&section(doc, key)?)).ok()
}

fn proxy_blocks(doc: &str) -> Option<Vec<Proxy>> {
    if let Some(items) = raw_items(doc) {
        let parsed = items
            .into_iter()
            .map(|yaml| {
                let (name, kind) = item_header(&yaml)?;
                Some(Proxy {
                    name,
                    kind,
                    yaml: yaml.trim_end().to_owned(),
                })
            })
            .collect();
        // 单独解析失败通常是引用了文档级锚点，退回按整个文档重排。
        if let Some(parsed) = parsed {
            return Some(parsed);
        }
    }
    let root: Value = serde_yaml_ng::from_str(doc).ok()?;
    root.get("proxies")?
        .as_sequence()?
        .iter()
        .map(|value| {
            let name = value.get("name")?.as_str()?.to_owned();
            let kind = value
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let yaml = serde_yaml_ng::to_string(value).ok()?;
            Some(Proxy {
                name,
                kind: kind.to_owned(),
                yaml: format!("- {}", yaml.trim_end().replace('\n', "\n  ")),
            })
        })
        .collect()
}

fn item_header(yaml: &str) -> Option<(String, String)> {
    let value: Value = serde_yaml_ng::from_str(yaml).ok()?;
    let item = value.as_sequence()?.first()?;
    let name = item.get("name")?.as_str()?.to_owned();
    let kind = item.get("type").and_then(Value::as_str).unwrap_or_default();
    Some((name, kind.to_owned()))
}

/// 原文按条目切分；`proxies` 为单行写法或缺失时返回 None。
fn raw_items(doc: &str) -> Option<Vec<String>> {
    let body = section(doc, "proxies")?;
    if !body_text(&body).trim_start().starts_with("- ") {
        return None;
    }
    let indent = body
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()?;
    let mut items = vec![];
    let mut cur: Vec<&str> = vec![];
    for line in &body {
        let starts_item = !line.trim().is_empty()
            && line.len() - line.trim_start().len() == indent
            && line.trim_start().starts_with("- ");
        if starts_item && !cur.is_empty() {
            items.push(body_text(&cur));
            cur.clear();
        }
        cur.push(line);
    }
    if !cur.is_empty() {
        items.push(body_text(&cur));
    }
    Some(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn filter(expr: &str) -> Filter {
        Filter::parse(expr).unwrap()
    }

    fn profile(doc: &str) -> Profile {
        Profile::parse(doc.as_bytes()).unwrap()
    }

    const NODES: &str = "proxies:
  - {name: JP-01, type: http, server: 127.0.0.1, port: 1}
  - {name: US-01, type: http, server: 127.0.0.1, port: 2}
";

    #[test]
    fn proxy_text_is_not_retyped() {
        let doc = "proxies:
  - {name: A, type: trojan, server: a, port: 1, password: 1e5}
  - {name: B, type: trojan, server: b, port: 1, password: 0x1F}
proxy-groups:
  - {name: Main, type: select, proxies: [A, B]}
rules: ['MATCH,Main']
";
        let p = profile(doc).filtered(&filter("")).unwrap();
        assert!(p.proxies[0].yaml.contains("password: 1e5"));
        assert!(p.proxies[1].yaml.contains("password: 0x1F"));
    }

    #[test]
    fn auto_groups_are_removed_and_rules_follow_main() {
        let doc = format!(
            "{NODES}proxy-groups:
  - {{name: Main, type: select, proxies: [Auto, JP-01, US-01]}}
  - {{name: Auto, type: url-test, proxies: [JP-01, US-01], url: 'http://x/204', interval: 300}}
rules:
  - DOMAIN,google.com,Auto
  - MATCH,Main
"
        );
        let p = profile(&doc).filtered(&filter("")).unwrap();
        assert_eq!(p.groups.len(), 1);
        assert_eq!(p.groups[0].proxies, ["JP-01", "US-01"]);
        assert_eq!(p.rules[0], "DOMAIN,google.com,Main");
    }

    #[test]
    fn filtered_away_node_rule_falls_back_to_main() {
        let doc = format!(
            "{NODES}proxy-groups:
  - {{name: Main, type: select, proxies: [JP-01, US-01]}}
rules:
  - DOMAIN,github.com,US-01
  - MATCH,Main
"
        );
        let p = profile(&doc).filtered(&filter("name=JP")).unwrap();
        assert_eq!(p.rules[0], "DOMAIN,github.com,Main");
    }

    #[test]
    fn main_group_expands_group_references() {
        let doc = format!(
            "{NODES}proxy-groups:
  - {{name: Main, type: select, proxies: [Auto, DIRECT]}}
  - {{name: Auto, type: url-test, proxies: [JP-01, US-01]}}
rules: ['MATCH,Main']
"
        );
        let p = profile(&doc).filtered(&filter("")).unwrap();
        assert_eq!(p.main_group().unwrap().proxies, ["JP-01", "US-01"]);
    }

    #[test]
    fn include_all_group_survives_without_members() {
        let doc = format!(
            "{NODES}proxy-groups:
  - {{name: Main, type: select, proxies: [JP-01, US-01]}}
  - {{name: All, type: select, include-all: true}}
rules: ['MATCH,Main']
"
        );
        let p = profile(&doc).filtered(&filter("")).unwrap();
        let all = p.groups.iter().find(|g| g.name == "All").unwrap();
        assert!(all.proxies.is_empty() && all.flag("include-all"));
    }

    #[test]
    fn emptied_group_is_removed_and_its_rules_retargeted() {
        let doc = format!(
            "{NODES}proxy-groups:
  - {{name: Main, type: select, proxies: [JP-01, US-01]}}
  - {{name: US, type: select, proxies: [US-01]}}
rules:
  - DOMAIN,netflix.com,US
  - MATCH,Main
"
        );
        let p = profile(&doc).filtered(&filter("name=JP")).unwrap();
        assert_eq!(p.groups.len(), 1);
        assert_eq!(p.rules[0], "DOMAIN,netflix.com,Main");
    }

    #[test]
    fn rule_providers_are_kept_and_checked() {
        let doc = format!(
            "{NODES}proxy-groups:
  - {{name: Main, type: select, proxies: [JP-01, US-01]}}
rule-providers:
  ads: {{type: http, behavior: domain, url: 'https://e/ads.yaml', path: ./ads.yaml, interval: 86400}}
rules:
  - RULE-SET,ads,REJECT
  - MATCH,Main
"
        );
        let p = profile(&doc).filtered(&filter("")).unwrap();
        assert!(p.providers().unwrap().get("ads").is_some());
        assert_eq!(p.rules[0], "RULE-SET,ads,REJECT");

        let broken = doc.replace("rule-providers:", "rule-providerz:");
        assert!(
            Profile::parse(broken.as_bytes())
                .unwrap_err()
                .to_string()
                .contains("rule-provider")
        );
    }

    #[test]
    fn zero_indented_sequences_are_parsed() {
        let doc = "proxies:
- name: A
  type: http
  server: 127.0.0.1
  port: 1
proxy-groups:
- name: Main
  type: select
  proxies:
  - A
rules:
- \"MATCH,Main\"
";
        let p = profile(doc).filtered(&filter("")).unwrap();
        assert_eq!(p.main_group().unwrap().proxies, ["A"]);
        assert!(p.proxies[0].yaml.starts_with("- name: A"));
    }

    #[test]
    fn document_anchors_fall_back_to_regenerated_proxies() {
        let doc = "x: &d {type: http, server: 127.0.0.1}
proxies:
  - {<<: *d, name: A, port: 1}
  - {<<: *d, name: B, port: 2}
proxy-groups:
  - {name: Main, type: select, proxies: [A, B]}
rules: ['MATCH,Main']
";
        let p = profile(doc).filtered(&filter("")).unwrap();
        assert_eq!(p.proxies.len(), 2);
        // 退回整体解析后锚点内容就地展开，内核仍按合并键读取。
        assert_eq!(p.proxies[0].name, "A");
        assert!(p.proxies[0].yaml.contains("server: 127.0.0.1"));
    }

    #[test]
    fn zero_matches_is_rejected() {
        let doc = format!(
            "{NODES}proxy-groups:
  - {{name: Main, type: select, proxies: [JP-01, US-01]}}
rules: ['MATCH,Main']
"
        );
        let error = profile(&doc).filtered(&filter("name=NOPE")).unwrap_err();
        assert!(error.to_string().contains("no matching node"));
    }
}
