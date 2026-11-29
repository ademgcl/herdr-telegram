//! Fleet report lookup and writes through the installed CLI.
use crate::types::Res;
use serde::Deserialize;
use serde_json::json;
use std::{collections::HashMap, path::PathBuf, process::Stdio, time::Duration};
use tokio::{io::AsyncWriteExt, process::Command};

pub(crate) const QUESTION_SEPARATOR: &str = " · ";

#[derive(Clone)]
pub(crate) struct Fleet {
    root: PathBuf,
    bin: PathBuf,
}

#[derive(Deserialize)]
pub(crate) struct Report {
    id: String,
    pub asks: Vec<Ask>,
    answers: HashMap<String, String>,
}

#[derive(Deserialize)]
pub(crate) struct Ask {
    pub id: String,
    pub text: String,
    pub options: Vec<String>,
}

impl Report {
    pub(crate) fn has_answer(&self, ask: &Ask, option: &str) -> bool {
        self.answers
            .get(&ask.id)
            .is_some_and(|value| value == option)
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
    pub(crate) fn new(root: PathBuf, bin: PathBuf) -> Self {
        Self { root, bin }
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
        let output = self
            .run(&["reports", "api", "load_report"], Some(input))
            .await?;
        let report: Report = serde_json::from_slice(&output)?;
        if report.id != id {
            return Err("Fleet report ID mismatch".into());
        }
        Ok(report)
    }

    pub(crate) async fn answer(&self, id: &str, ask: &str, option: &str) -> Res<()> {
        self.run(&["report", "answer", id, ask, option], None)
            .await?;
        Ok(())
    }

    pub(crate) async fn reply(&self, id: &str, text: &str) -> Res<()> {
        self.run(&["report", "reply", id, text], None).await?;
        Ok(())
    }

    async fn run(&self, args: &[&str], input: Option<Vec<u8>>) -> Res<Vec<u8>> {
        let capture = input.is_some();
        let mut child = Command::new(&self.bin)
            .current_dir(&self.root)
            .env("FLEET_ROOT", &self.root)
            .args(args)
            .stdin(if capture {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(if capture {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let output = tokio::time::timeout(Duration::from_secs(5), async {
            if let Some(input) = input
                && let Some(mut stdin) = child.stdin.take()
            {
                stdin.write_all(&input).await?;
            }
            child.wait_with_output().await
        })
        .await??;
        if !output.status.success() {
            return Err("Fleet command failed".into());
        }
        Ok(output.stdout)
    }
}
