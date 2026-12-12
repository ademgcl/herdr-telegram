//! Primary owner DM only. Fleet sends to its configured chat, never an arbitrary caller.
use crate::{state::AppState, types::Res};
use serde_json::Value;

pub(crate) fn handle(s: &AppState, chat: i64, msg: &Value) -> bool {
    let Some(text) = msg["text"].as_str().map(str::trim) else {
        return false;
    };
    let text = if text == "bana at" && s.cfg.fleet.is_some() {
        "/dinle"
    } else {
        text
    };
    let mut words = text.split_whitespace();
    let (list, id) = match super::forum::bare_cmd(words.next().unwrap_or_default()) {
        "/liste" => (true, None),
        "/dinle" => (false, words.next().map(str::to_owned)),
        _ => return false,
    };
    start(s, chat, list, id, words.next().is_some());
    true
}

pub(crate) fn request(s: &AppState, from: i64, list: bool) {
    start(s, from, list, None, false);
}

fn start(s: &AppState, chat: i64, list: bool, id: Option<String>, invalid: bool) {
    let Some(fleet) = &s.cfg.fleet else {
        return;
    };
    if fleet.chat != Some(chat) {
        return;
    }
    // Do not stall the update pump or queue duplicate batches while speech is running.
    let permit = fleet.delivery.clone().try_acquire_owned();
    let s = s.clone();
    tokio::spawn(async move {
        let _permit = match permit {
            Ok(permit) if !invalid => permit,
            _ => {
                let hint = if invalid {
                    "/liste veya /dinle [id]"
                } else {
                    "Önceki istek sürüyor."
                };
                s.tg.send_silent(chat, None, hint).await;
                return;
            }
        };
        if run(&s, chat, list, id.as_deref()).await.is_err() {
            s.tg.send_silent(chat, None, "Fleet isteği tamamlanamadı.")
                .await;
        }
    });
}

async fn run(s: &AppState, chat: i64, list: bool, id: Option<&str>) -> Res<()> {
    let fleet = s.cfg.fleet.as_ref().ok_or("Fleet unavailable")?;
    let skip = &s.cfg.skip_workspaces;
    let reports = fleet.decisions(skip, id, list).await?;
    if reports.is_empty() {
        let text = if id.is_some() {
            "rapor bulunamadı"
        } else {
            "bekleyen karar yok"
        };
        s.tg.send_msg(chat, None, text, None).await;
    } else if list {
        let mut lines = String::new();
        for report in reports {
            let title: String = report.title.chars().take(120).collect();
            let line = format!("{} · {title}\n", report.id);
            if lines.len() + line.len() > 4000 {
                s.tg.send_msg(chat, None, lines.trim_end(), None).await;
                lines.clear();
            }
            lines.push_str(&line);
        }
        s.tg.send_msg(chat, None, lines.trim_end(), None).await;
    } else {
        let mut result = Ok(());
        for report in reports {
            if let Err(error) = fleet.speak(&report, skip).await {
                result = Err(error);
            }
        }
        result?;
    }
    Ok(())
}
