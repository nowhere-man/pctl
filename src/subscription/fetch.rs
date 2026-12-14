use anyhow::{Context, Result, ensure};
use reqwest::{Url, blocking::Client};
use std::{io::Read, time::Duration};

pub fn host(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(String::from))
        .unwrap_or_else(|| "未知".into())
}
pub fn fetch(url: &str) -> Result<Vec<u8>> {
    let parsed = Url::parse(url).context("订阅 URL 无效")?;
    ensure!(
        matches!(parsed.scheme(), "https" | "http") && parsed.has_host(),
        "请输入 HTTP 或 HTTPS 订阅 URL"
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
        .context("订阅直连下载失败")?;
    let mut body = vec![];
    let limit = 16 * 1024 * 1024;
    response
        .take(limit + 1)
        .read_to_end(&mut body)
        .context("读取订阅失败")?;
    ensure!(body.len() <= limit as usize, "订阅超过 16 MiB");
    Ok(body)
}
