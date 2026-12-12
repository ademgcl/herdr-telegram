//! Resolve both list and voice requests against the same Fleet disclosure policy.
use super::{Fleet, valid_id};
use crate::{herdr::workspace_filter::WorkspaceFilter, types::Res};
use serde::Deserialize;
use serde_json::json;
use std::{process::Stdio, time::Duration};

#[derive(Deserialize)]
struct Settings {
    project: Vec<Project>,
    #[serde(default)]
    speech: Speech,
}

#[derive(Default, Deserialize)]
struct Speech {
    telegram_limit: Option<usize>,
}

#[derive(Deserialize)]
struct Project {
    name: String,
    telegram_mirror: Option<bool>,
    #[serde(default)]
    workspaces: Vec<String>,
}

impl Settings {
    fn allows(&self, name: &str, skip: &WorkspaceFilter) -> bool {
        // A project can have multiple roots. Any exclusion wins across all of them.
        let mut matches = self.project.iter().filter(|p| p.name == name).peekable();
        skip.allows_label(name)
            && matches.peek().is_some()
            && matches.all(|p| {
                p.telegram_mirror != Some(false)
                    && p.workspaces.iter().all(|w| skip.allows_label(w))
            })
    }
}

#[derive(Deserialize)]
pub(crate) struct Decision {
    pub id: String,
    pub title: String,
    project: String,
    open_asks: usize,
    archived: bool,
    obsolete: bool,
}

impl Fleet {
    async fn settings(&self) -> Res<Settings> {
        let file = tokio::fs::read_to_string(self.root.join(".fleet/config.toml")).await?;
        Ok(toml::from_str(&file)?)
    }

    pub(crate) async fn decisions(
        &self,
        skip: &WorkspaceFilter,
        id: Option<&str>,
        list: bool,
    ) -> Res<Vec<Decision>> {
        let reports: Vec<Decision> = self.api("list_reports", json!([false])).await?;
        let cfg = self.settings().await?;
        let limit = if list {
            usize::MAX
        } else {
            cfg.speech.telegram_limit.unwrap_or(5).clamp(1, 100)
        };
        // Fleet returns newest first. An explicit ID may also select a closed report.
        Ok(reports
            .into_iter()
            .rev()
            .filter(|r| {
                valid_id(&r.id)
                    && cfg.allows(&r.project, skip)
                    && match id {
                        Some(id) => r.id == id,
                        None => !r.archived && !r.obsolete && r.open_asks > 0,
                    }
            })
            .take(limit)
            .collect())
    }

    pub(crate) async fn speak(&self, report: &Decision, skip: &WorkspaceFilter) -> Res<()> {
        // A previous note may have taken minutes. Recheck project and policy before each send.
        #[derive(Deserialize)]
        struct Identity {
            id: String,
            project: String,
        }
        let current: Identity = self.api("load_report", json!([report.id, false])).await?;
        if current.id != report.id
            || current.project != report.project
            || !self.settings().await?.allows(&current.project, skip)
        {
            return Err("Fleet delivery refused".into());
        }
        let status = tokio::time::timeout(
            Duration::from_secs(600),
            self.command()
                .args(["report", "speak", &report.id, "--telegram"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .status(),
        )
        .await??;
        if !status.success() {
            return Err("Fleet delivery failed".into());
        }
        Ok(())
    }
}
