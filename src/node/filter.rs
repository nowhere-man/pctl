use anyhow::{Context, Result};
use regex::{Regex, RegexBuilder};
pub fn filter(s: &str) -> Result<Regex> {
    RegexBuilder::new(s)
        .case_insensitive(true)
        .build()
        .with_context(|| format!("invalid filter regex: {s}"))
}
#[test]
fn matches_names() {
    let re = filter("JP|台湾").unwrap();
    assert!(re.is_match("jp01") && re.is_match("台湾01") && !re.is_match("HK"));
    assert!(filter("").unwrap().is_match("任意"));
    assert!(filter("[").is_err());
}
