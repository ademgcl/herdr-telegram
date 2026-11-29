//! Fleet report lookup via CLI and human answers via the dashboard.
use crate::types::Res;
use reqwest::{Client, StatusCode, Url, header};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashMap, path::PathBuf, process::Stdio, time::Duration};
use tokio::{io::AsyncWriteExt, process::Command};

pub(crate) const QUESTION_SEPARATOR: &str = " · ";

#[derive(Clone)]
pub(crate) struct Fleet {
    root: PathBuf,
    bin: PathBuf,
    dashboard: Url,
    dashboard_token_file: PathBuf,
}

#[derive(Deserialize)]
pub(crate) struct Report {
    id: String,
    pub asks: Vec<Ask>,
    state: Vec<Value>,
}

#[derive(Deserialize)]
pub(crate) struct Ask {
    pub id: String,
    pub text: String,
    pub options: Vec<String>,
}

impl Report {
    pub(crate) fn has_human_answer(&self, ask: &Ask, option: &str) -> bool {
        self.state
            .iter()
            .rev()
            .find(|event| event["type"] == "answer" && event["ask"] == ask.id)
            .is_some_and(|event| event["who"] == "you" && event["option"] == option)
    }
}

pub(crate) fn question_id(text: &str) -> Option<&str> {
    let (id, _) = text.split_once(QUESTION_SEPARATOR)?;
    (!id.is_empty()
        && id.len() <= 80
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'))
    .then_some(id)
}

impl Fleet {
    pub(crate) fn new(
        root: PathBuf,
        bin: PathBuf,
        dashboard: Url,
        dashboard_token_file: PathBuf,
    ) -> Self {
        Self {
            root,
            bin,
            dashboard,
            dashboard_token_file,
        }
    }

    pub(crate) async fn report_id(&self, number: u64) -> Res<String> {
        let path = self.root.join(".fleet/state/telegram-reports.json");
        let raw = tokio::fs::read(path).await?;
        let reports: HashMap<u64, String> = serde_json::from_slice(&raw)?;
        reports
            .get(&number)
            .cloned()
            .ok_or_else(|| "unknown Fleet report number".into())
    }

    pub(crate) async fn load_report(&self, id: &str) -> Res<Report> {
        // The plural subcommand exposes Fleet's structured report API.
        let input = serde_json::to_vec(&json!({"root": self.root, "args": [id, false]}))?;
        let mut child = Command::new(&self.bin)
            .current_dir(&self.root)
            .env("FLEET_ROOT", &self.root)
            .args(["reports", "api", "load_report"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let output = tokio::time::timeout(Duration::from_secs(5), async {
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(&input).await?;
            }
            child.wait_with_output().await
        })
        .await??;
        if !output.status.success() {
            return Err("Fleet command failed".into());
        }
        let report: Report = serde_json::from_slice(&output.stdout)?;
        if report.id != id {
            return Err("Fleet report ID mismatch".into());
        }
        Ok(report)
    }

    pub(crate) async fn answer(&self, http: &Client, id: &str, ask: &str, option: &str) -> Res<()> {
        self.post(http, id, "answer", json!({"ask": ask, "option": option}))
            .await
    }

    pub(crate) async fn reply(&self, http: &Client, id: &str, text: &str) -> Res<()> {
        self.post(http, id, "reply", json!({"text": text})).await
    }

    async fn post(&self, http: &Client, id: &str, action: &str, body: Value) -> Res<()> {
        let mut url = self.dashboard.clone();
        url.path_segments_mut()
            .map_err(|_| "invalid Fleet dashboard URL")?
            .pop_if_empty()
            .extend(["api", "reports", id, action]);
        let token = tokio::fs::read_to_string(&self.dashboard_token_file)
            .await
            .map_err(|_| "Fleet dashboard token unavailable")?;
        let token = token.trim();
        if token.is_empty() {
            return Err("Fleet dashboard token unavailable".into());
        }
        let mut cookie = header::HeaderValue::from_str(&format!("fleet_t={token}"))
            .map_err(|_| "invalid Fleet dashboard token")?;
        cookie.set_sensitive(true);
        let response = http
            .post(url)
            .header("X-Fleet-Action", "1")
            .header(header::COOKIE, cookie)
            .json(&body)
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .map_err(|_| "Fleet dashboard request failed")?;
        if response.status() != StatusCode::OK {
            return Err("Fleet dashboard rejected the request".into());
        }
        let result: Value = response
            .json()
            .await
            .map_err(|_| "invalid Fleet dashboard response")?;
        if result["ok"].as_bool() != Some(true) {
            return Err("Fleet dashboard did not confirm the write".into());
        }
        Ok(())
    }
}
