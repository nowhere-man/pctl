use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Serialize, Deserialize, Clone)]
pub struct Profile {
    pub proxies: Vec<Value>,
    #[serde(rename = "proxy-groups")]
    pub groups: Vec<Group>,
    pub rules: Vec<String>,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Group {
    pub name: String,
    #[serde(rename = "type")]
    kind: String,
    pub proxies: Vec<String>,
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && !name.chars().any(char::is_control) && !matches!(name, "." | "..")
}

impl Profile {
    pub fn parse(data: &[u8]) -> Result<Self> {
        serde_yaml_ng::from_slice(data).map_err(|_| {
            anyhow::anyhow!("需要包含 proxies、proxy-groups、rules 的 Clash/Mihomo YAML 订阅")
        })
    }
    pub fn main_group(&self) -> Result<&Group> {
        let (kind, target) = self
            .rules
            .last()
            .and_then(|v| v.split_once(','))
            .context("缺少 MATCH 规则")?;
        ensure!(
            kind.trim().eq_ignore_ascii_case("MATCH"),
            "最后一条规则必须是 MATCH"
        );
        self.groups
            .iter()
            .find(|g| g.name == target.trim() && g.kind == "select")
            .context("MATCH 必须指定一个 select 主策略组")
    }
    pub fn filtered(mut self, filter: &Regex) -> Result<Self> {
        let mut known: HashSet<String> = [
            "DIRECT",
            "REJECT",
            "REJECT-DROP",
            "PASS",
            "COMPATIBLE",
            "GLOBAL",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let mut keep = known.clone();
        let mut nodes = HashSet::new();
        for item in &self.proxies {
            let name = item["name"].as_str().context("节点缺少名称")?;
            ensure!(
                valid_name(name) && known.insert(name.to_owned()),
                "节点名称无效或重复"
            );
            if filter.is_match(name) {
                nodes.insert(name.to_owned());
                keep.insert(name.to_owned());
            }
        }
        self.proxies
            .retain(|p| nodes.contains(p["name"].as_str().unwrap()));
        let main = self.main_group()?.name.clone();
        for g in &self.groups {
            ensure!(
                valid_name(&g.name) && known.insert(g.name.clone()),
                "策略组名称无效或重复"
            );
            match g.kind.as_str() {
                "select" => {
                    keep.insert(g.name.clone());
                }
                "url-test" | "fallback" => {}
                _ => bail!("不支持的策略组类型"),
            }
        }
        self.groups.retain(|g| g.kind == "select");
        for g in &mut self.groups {
            ensure!(
                g.proxies.iter().all(|p| known.contains(p)),
                "策略组引用未知节点"
            );
            if g.name == main {
                g.proxies.retain(|n| nodes.contains(n));
                ensure!(!g.proxies.is_empty(), "主策略组没有匹配节点，请检查 filter");
            } else {
                ensure!(
                    g.proxies.first().is_some_and(|n| keep.contains(n)),
                    "过滤将改变其他策略组的默认选择"
                );
                g.proxies.retain(|n| keep.contains(n));
            }
        }
        Ok(self)
    }
}
