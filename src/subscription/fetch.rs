use anyhow::{Context, Result, ensure};
use reqwest::{Url, blocking::Client};
use std::{io::Read, time::Duration};

pub fn host(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(String::from))
        .unwrap_or_else(|| "unknown".into())
}
pub fn fetch(url: &str) -> Result<Vec<u8>> {
    let parsed = Url::parse(url).context("invalid subscription URL")?;
    ensure!(
        matches!(parsed.scheme(), "https" | "http") && parsed.has_host(),
        "the subscription URL must use HTTP or HTTPS"
    );
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(30))
        .user_agent("clash.meta")
        .build()?;
    let response = client
        .get(parsed)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.without_url())
        .context("subscription download failed")?;
    let mut body = vec![];
    let limit = 16 * 1024 * 1024;
    response
        .take(limit + 1)
        .read_to_end(&mut body)
        .context("cannot read the subscription")?;
    ensure!(
        body.len() <= limit as usize,
        "the subscription exceeds 16 MiB"
    );
    Ok(body)
}
