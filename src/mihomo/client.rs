use crate::state::Paths;
use anyhow::{Context, Result, ensure};
use reqwest::{Url, blocking::Client};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

pub struct Controller(Client);
impl Controller {
    pub fn new(p: &Paths) -> Result<Self> {
        Ok(Self(
            Client::builder()
                .no_proxy()
                .unix_socket(p.socket.clone())
                .timeout(Duration::from_secs(15))
                .build()?,
        ))
    }
    fn url(parts: &[&str]) -> Url {
        let mut url = Url::parse("http://localhost/").unwrap();
        url.path_segments_mut().unwrap().clear().extend(parts);
        url
    }
    pub fn ready(&self) -> bool {
        self.0
            .get(Self::url(&["version"]))
            .timeout(Duration::from_millis(500))
            .send()
            .is_ok_and(|r| r.status().is_success())
    }
    pub fn reload(&self, file: &Path) -> Result<()> {
        self.0
            .put(Self::url(&["configs"]))
            .json(&json!({"path":file}))
            .send()?
            .error_for_status()?;
        Ok(())
    }
    pub fn current(&self, group: &str) -> Result<String> {
        let result: Value = self
            .0
            .get(Self::url(&["proxies", group]))
            .send()?
            .error_for_status()?
            .json()?;
        result["now"]
            .as_str()
            .map(String::from)
            .context("cannot read the main group")
    }
    pub fn select(&self, group: &str, name: &str) -> Result<()> {
        self.0
            .put(Self::url(&["proxies", group]))
            .json(&json!({"name":name}))
            .send()?
            .error_for_status()?;
        ensure!(self.current(group)? == name, "the node did not switch");
        Ok(())
    }
    pub fn delay(&self, name: &str) -> Option<u64> {
        let v: Value = self
            .0
            .get(Self::url(&["proxies", name, "delay"]))
            .query(&[
                ("timeout", "5000"),
                ("url", "https://www.gstatic.com/generate_204"),
            ])
            .timeout(Duration::from_secs(7))
            .send()
            .ok()?
            .error_for_status()
            .ok()?
            .json()
            .ok()?;
        v["delay"].as_u64()
    }
}
