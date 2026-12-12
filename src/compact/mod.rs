//! Compact forum. Fixed topics never enter the pane map or its cleanup paths.
mod panel;
use crate::{
    state::{AppState, State, state_dir},
    topics::storage::TopicStorage,
    types::Res,
    ui,
};
use serde_json::Value;
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

const HOME: &str = "🏠 Kontrol Merkezi";
const DECISIONS: &str = "🔴 Karar Bekleyenler";
const REPORTS: &str = "📋 Raporlar";
const HUBS: [&str; 3] = [HOME, DECISIONS, REPORTS];
pub const RESET: &str = "Kompakt görünümde toplu konu yenileme kapalı. /agents ile paneli aç.";

pub struct Compact {
    hubs: TopicStorage,
    busy: Semaphore,
    // Only tracked while a mapped agent is continuously idle.
    idle: Mutex<std::collections::HashMap<i64, Instant>>,
    page: Mutex<String>,
    pending: Mutex<Vec<(Instant, String)>>,
    errors: Mutex<Vec<(Instant, String)>>,
}

impl Compact {
    pub fn new(chat: i64) -> Self {
        Self {
            hubs: TopicStorage::at(state_dir().join(format!("hubs-{chat}.state"))),
            busy: Semaphore::new(1),
            idle: Mutex::default(),
            page: Mutex::new("home".into()),
            pending: Mutex::default(),
            errors: Mutex::default(),
        }
    }
    pub fn hub(&self, thread: i64) -> bool {
        self.hubs.get_pane(thread).is_some()
    }
    fn thread(&self, key: &str) -> Option<i64> {
        self.hubs.get_thread(key).filter(|t| *t > 1)
    }
    fn link(&self, chat: i64, key: &str) -> Option<Value> {
        let url = ui::topic_link(chat, self.thread(key)?)?;
        Some(ui::url_btn(key, &url))
    }
    async fn ensure(&self, s: &AppState, chat: i64) -> Res<()> {
        for key in HUBS {
            if self.thread(key).is_some() {
                continue;
            }
            let thread = s.tg.create_forum_topic(chat, key, None).await?;
            if thread <= 1 || self.hub(thread) || s.topics.pane_of_thread(thread).is_some() {
                return Err("ambiguous topic id".into());
            }
            self.hubs.insert_with_title(key.into(), thread, key);
        }
        Ok(())
    }
    async fn render(&self, s: &AppState, chat: i64, page: &str) -> Res<()> {
        let thread = self.thread(HOME).ok_or("no control topic")?;
        let (text, kb) = panel::view(self, s, chat, page).await?;
        if let Some(mid) = self.hubs.get_pin(HOME) {
            match s.tg.try_edit_msg(chat, mid, &text, Some(kb.clone())).await {
                Ok(()) => return Ok(()),
                Err(e)
                    if e.to_string()
                        .to_lowercase()
                        .contains("message to edit not found") => {}
                Err(e) => return Err(e),
            }
        }
        let mid = s.tg.compact_post(chat, thread, &text, Some(kb)).await?;
        self.hubs.set_pin_if_thread(HOME, thread, mid);
        Ok(())
    }

    pub async fn tick(&self, s: &AppState) {
        let Some(chat) = s.cfg.forum else { return };
        let Ok(_guard) = self.busy.try_acquire() else {
            return;
        };
        if self.ensure(s, chat).await.is_err() {
            eprintln!("[compact] topic setup incomplete");
            return;
        }
        self.archive_idle(s, Instant::now()).await;
        let page = self.page.lock().unwrap().clone();
        if self.render(s, chat, &page).await.is_err() {
            eprintln!("[compact] panel unavailable")
        }
        let batch = self.pending.lock().unwrap().clone();
        if batch.is_empty() {
            return;
        }
        let Ok(rows) = s.visible_agents().await else {
            return;
        };
        let mut lines = Vec::new();
        for (_, pane) in &batch {
            if let Some(row) = rows
                .iter()
                .find(|r| &r.pane == pane && matches!(r.status.as_str(), "idle" | "done"))
            {
                lines.push(format!(
                    "✓ {} · {}",
                    row.pane,
                    ui::btn_label(&crate::types::mask_home(&row.title))
                ));
            }
        }
        if !lines.is_empty() {
            let Some(th) = self.thread(REPORTS) else {
                return;
            };
            let text = format!("Tamamlanan işler · {}\n{}", lines.len(), lines.join("\n"));
            if s.tg.compact_post(chat, th, &text, None).await.is_err() {
                return;
            }
        }
        self.pending
            .lock()
            .unwrap()
            .retain(|item| !batch.contains(item));
    }

    async fn free(s: &AppState, pane: &str) -> bool {
        !s.job_live(pane).await && !s.pending.lock().await.contains_key(pane)
    }
    pub(crate) async fn archive_idle(&self, s: &AppState, now: Instant) {
        let mapped = s.topics.all_mappings();
        if mapped.is_empty() {
            self.idle.lock().unwrap().clear();
            return;
        }
        let Ok(rows) = s.visible_agents().await else {
            self.idle.lock().unwrap().clear();
            return;
        };
        let mut idle = std::collections::HashMap::new();
        for row in rows {
            if let Some(&th) = mapped.get(&row.pane)
                && matches!(row.status.as_str(), "done" | "idle")
                && Self::free(s, &row.pane).await
            {
                idle.insert(th, row.pane);
            }
        }
        self.idle
            .lock()
            .unwrap()
            .retain(|th, _| idle.contains_key(th));
        for (th, pane) in idle {
            let since = *self.idle.lock().unwrap().entry(th).or_insert(now);
            if s.last_change
                .lock()
                .await
                .get(&pane)
                .is_some_and(|at| *at > since)
            {
                self.idle.lock().unwrap().remove(&th);
                continue;
            }
            if now.saturating_duration_since(since) < Duration::from_secs(900) {
                continue;
            }
            if crate::herdr::client::get_agent(&s.cfg.socket, &pane)
                .await
                .is_ok_and(|a| matches!(a.status.as_str(), "idle" | "done"))
                && s.topics.storage.get_thread(&pane) == Some(th)
                && Self::free(s, &pane).await
                && s.topics.close_topic_for_thread(&pane, th).await
            {
                self.idle.lock().unwrap().remove(&th);
            }
        }
    }

    pub fn completed(&self, pane: &str) {
        let mut pending = self.pending.lock().unwrap();
        pending.retain(|(at, p)| at.elapsed() < Duration::from_secs(3600) && p != pane);
        if pending.len() >= 30 {
            pending.remove(0);
        }
        pending.push((Instant::now(), pane.into()));
    }

    pub async fn error(&self, s: &AppState, pane: &str) {
        if let (Some(chat), Some(th)) = (s.cfg.forum, self.thread(DECISIONS))
            && due(&mut self.errors.lock().unwrap(), pane, Instant::now())
        {
            s.tg.send_msg(
                chat,
                Some(th),
                &format!("⚠️ {pane} · Hata bildirildi"),
                None,
            )
            .await;
        }
    }
    pub async fn show(&self, s: &AppState, chat: i64, thread: Option<i64>) {
        if let Ok(_guard) = self.busy.try_acquire() {
            *self.page.lock().unwrap() = "home".into();
            if self.ensure(s, chat).await.is_err() || self.render(s, chat, "home").await.is_err() {
                s.tg.send_silent(chat, thread, "Kontrol paneli açılamadı.")
                    .await;
                return;
            }
        }
        if thread != self.thread(HOME)
            && let Some(link) = self.link(chat, HOME)
        {
            s.tg.send_msg(
                chat,
                thread,
                "Kontrol paneli",
                Some(serde_json::json!([[link]])),
            )
            .await;
        }
    }

    pub async fn tap(
        &self,
        s: &AppState,
        from: i64,
        chat: i64,
        thread: Option<i64>,
        mid: i64,
        action: &str,
    ) {
        if s.cfg.forum != Some(chat)
            || thread.is_none()
            || thread != self.thread(HOME)
            || self.hubs.get_pin(HOME) != Some(mid)
        {
            return;
        }
        let Ok(_guard) = self.busy.try_acquire() else {
            return;
        };
        let mut page = action.to_owned();
        if matches!(action, "listen" | "list") {
            crate::handlers::fleet_voice::request(s, from, action == "list");
            return;
        }
        if action == "refresh" {
            page = self.page.lock().unwrap().clone();
        }
        if let Some(pane) = action.strip_prefix("open:") {
            if *self.page.lock().unwrap() != format!("agent:{pane}") {
                return;
            }
            if let (Ok(rows), Ok(spaces)) = (s.visible_agents().await, s.visible_workspaces().await)
                && let Some(row) = rows.iter().find(|r| r.pane == pane)
                && let Some(ws) = spaces.iter().find(|w| w.id == row.ws)
            {
                s.topics.sync_topic_prune(pane, &row.kind, &ws.label).await;
            }
            page = format!("agent:{pane}");
        }
        if self.render(s, chat, &page).await.is_ok() {
            *self.page.lock().unwrap() = page;
        }
    }
}

fn due(history: &mut Vec<(Instant, String)>, pane: &str, now: Instant) -> bool {
    history.retain(|(at, _)| now.duration_since(*at) < Duration::from_secs(300));
    if history.iter().any(|(_, p)| p == pane) {
        return false;
    }
    history.push((now, pane.into()));
    true
}

impl State {
    pub(crate) fn decision_thread(&self, pane: &str) -> Option<i64> {
        match &self.compact {
            Some(c) => c.thread(DECISIONS),
            None => self.topics.storage.get_thread(pane),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn error_bursts_expire_by_pane() {
        let mut history = vec![];
        let now = Instant::now();
        assert!(due(&mut history, "a", now));
        assert!(!due(&mut history, "a", now));
        assert!(due(&mut history, "b", now));
        assert!(due(&mut history, "a", now + Duration::from_secs(300)));
    }
}
