use anyhow::{Context, Result, bail};
use regex::{Regex, RegexBuilder};

/// 过滤表达式：`&&` 连接的子句，全部满足才保留节点。
/// 子句形如 `name=JP|KR`、`type!=http|socks5`，右侧是忽略大小写的正则。
#[derive(Debug)]
pub struct Filter(Vec<Clause>);

#[derive(Debug)]
struct Clause {
    /// true 匹配节点类型，false 匹配节点名称。
    kind: bool,
    negate: bool,
    pattern: Regex,
}

impl Filter {
    pub fn parse(expr: &str) -> Result<Self> {
        expr.split("&&")
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(Clause::parse)
            .collect::<Result<Vec<_>>>()
            .map(Self)
    }

    pub fn matches(&self, name: &str, kind: &str) -> bool {
        self.0.iter().all(|clause| {
            let value = if clause.kind { kind } else { name };
            clause.pattern.is_match(value) != clause.negate
        })
    }
}

impl Clause {
    fn parse(part: &str) -> Result<Self> {
        for (key, kind) in [("name", false), ("type", true)] {
            let Some(rest) = part.strip_prefix(key) else {
                continue;
            };
            let (negate, pattern) = if let Some(p) = rest.strip_prefix("!=") {
                (true, p)
            } else if let Some(p) = rest.strip_prefix("==") {
                (false, p)
            } else if let Some(p) = rest.strip_prefix('=') {
                (false, p)
            } else {
                continue;
            };
            return Ok(Self {
                kind,
                negate,
                pattern: compile(pattern)?,
            });
        }
        bail!("filter clause must start with name= or type=: {part}")
    }
}

fn compile(pattern: &str) -> Result<Regex> {
    RegexBuilder::new(pattern.trim())
        .case_insensitive(true)
        .build()
        .with_context(|| format!("invalid filter regex: {pattern}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(expr: &str, name: &str, kind: &str) -> bool {
        Filter::parse(expr).unwrap().matches(name, kind)
    }

    #[test]
    fn filters_by_name_and_type() {
        assert!(matches("name=jp|台湾", "jp01", "trojan"));
        assert!(matches("name=jp|台湾", "台湾01", "trojan"));
        assert!(!matches("name=jp|台湾", "HK", "trojan"));
        assert!(matches("", "任意", "trojan"));

        assert!(matches("type!=http|socks5", "JP-01", "trojan"));
        assert!(!matches("type!=http|socks5", "JP-01", "http"));
        assert!(!matches("type!=http|socks5", "JP-01", "SOCKS5"));

        assert!(matches("type!=http&&name==jp|kr", "JP-01", "trojan"));
        assert!(!matches("type!=http&&name==jp|kr", "US-01", "trojan"));
        assert!(!matches("type!=http&&name==jp|kr", "JP-01", "http"));
        assert!(matches("type=trojan|vless", "JP-01", "Vless"));
        assert!(!matches("type=trojan|vless", "JP-01", "ss"));
    }

    #[test]
    fn clauses_need_a_field_prefix() {
        let error = Filter::parse("JP|KR").unwrap_err().to_string();
        assert!(error.contains("name= or type="), "{error}");
        assert!(Filter::parse("nameserver").is_err());
    }

    #[test]
    fn invalid_regex_is_rejected() {
        assert!(Filter::parse("type!=[http").is_err());
        assert!(Filter::parse("name=[a-").is_err());
    }
}
