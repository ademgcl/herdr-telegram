use crate::types::Res;
use serde_json::{Value, json};
use std::time::Duration;

/// Test-only: the e2e harness points the client at a local fake API.
/// Written once per binary from the shared fake's own startup, read by
/// every `new` — a `OnceLock` publishes it safely, where the old
/// `set_var` per test raced live `env::var` readers (Edition 2024 UB)
/// and needed the whole-suite lock to stay coherent.
#[cfg(test)]
static FAKE_BASE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

#[cfg(test)]
pub(crate) fn set_fake_base(url: String) {
    let _ = FAKE_BASE.set(url);
}

#[derive(Clone)]
pub struct TelegramClient {
    token: String,
    /// API root. `new` pins the real endpoint; the e2e testkit points
    /// it at a local fake so every send/edit/delete is observable.
    base: String,
    http: reqwest::Client,
}

impl TelegramClient {
    pub fn new(token: String) -> Res<Self> {
        // Test builds only: the e2e harness points the client at a local
        // fake API (State owns the client behind an Arc, so the harness
        // cannot swap the field). Release builds never read it — the
        // endpoint is pinned in code.
        #[cfg(test)]
        let base = FAKE_BASE
            .get()
            .cloned()
            .unwrap_or_else(|| "https://api.telegram.org".to_string());
        #[cfg(not(test))]
        let base = "https://api.telegram.org".to_string();
        let telegram_origin = reqwest::Url::parse(&base)?.origin();
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::custom(move |attempt| {
                // Keep Telegram redirects. Dashboard writes must get a
                // response from the configured endpoint itself.
                if attempt
                    .previous()
                    .first()
                    .is_some_and(|url| url.origin() == telegram_origin)
                {
                    reqwest::redirect::Policy::default().redirect(attempt)
                } else {
                    attempt.stop()
                }
            }))
            .build()?;
        Ok(Self { token, base, http })
    }

    pub(crate) fn http(&self) -> &reqwest::Client {
        &self.http
    }

    pub fn redact(&self, s: &str) -> String {
        if self.token.is_empty() {
            return s.to_string();
        }
        s.replace(&self.token, "<redacted>")
    }

    pub async fn call(&self, method: &str, body: Value, timeout: Duration) -> Res<Value> {
        let url = format!("{}/bot{}/{}", self.base, self.token, method);
        // Redact at the source: reqwest::Error's Display embeds the
        // request URL including the bot token — returning it raw leaks
        // the token to every caller that logs the error.
        let resp = self
            .http
            .post(&url)
            .json(&body)
            .timeout(timeout)
            .send()
            .await
            .map_err(|e| {
                // `Res` erases the reqwest type, so no downcast verdict
                // can ever fire on send-stage errors — and
                // `e.to_string()` shows only the
                // outer "error sending request" line, hiding the inner
                // timeout/connect cause from `is_transient_msg`. Tag
                // transport faults here so the retry loop sees them.
                // `is_request` covers mid-request resets (connected, then
                // dropped while sending) — connect/timeout alone miss them.
                if send_stage_transient(&e) {
                    let m = self.redact(&e.to_string());
                    format!("service unavailable (transient transport): {m}")
                } else {
                    self.redact(&e.to_string())
                }
            })?;
        let status = resp.status();
        // `.timeout()` above covers `.send()` (headers) only — a stalled
        // body would hang the poll/watchdog loop inside `json()`. Bound
        // the read with the same budget instead of hanging forever.
        // Read as text first: proxy/CF 502 HTML bodies are not JSON —
        // a straight `resp.json()` turns them into a reqwest decode
        // error that matches neither the transient set nor the
        // token-death check (zero retries / missed FATAL). Map decode
        // failures and 5xx statuses to a transient string instead.
        let text = tokio::time::timeout(timeout, resp.text())
            .await
            .map_err(|_| "telegram response timed out")?
            .map_err(|e| {
                let m = self.redact(&e.to_string());
                format!("telegram http {status}: service unavailable ({m})")
            })?;
        let v: Value = serde_json::from_str(&text).map_err(|e| {
            let snippet: String = text.chars().take(120).collect();
            let m = self.redact(&snippet);
            if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                format!("telegram http {status}: service unavailable ({m} {e})")
            } else {
                // Preserve token-death markers ("Unauthorized",
                // "Not Found") when the body carries them so
                // `is_unauthorized` FATALs instead of transient-retrying
                // a dead token; otherwise still retryable once via the
                // transient marker.
                let low = m.to_lowercase();
                if low.contains("unauthorized") || low.contains("not found") {
                    format!("telegram http {status}: {m} ({e})")
                } else {
                    format!("telegram http {status}: service unavailable ({m} {e})")
                }
            }
        })?;
        if v["ok"].as_bool() != Some(true) {
            let desc = v["description"].as_str().unwrap_or("telegram error");
            return Err(desc.to_string().into());
        }
        Ok(v.get("result").cloned().unwrap_or(Value::Null))
    }

    pub async fn get_me(&self) -> Res<Value> {
        self.call_retrying("getMe", json!({}), Duration::from_secs(15))
            .await
    }

    /// Global menu table: (command, description). Single source for the
    /// setMyCommands payload and its scope test. Scope tags live in the
    /// descriptions: untagged = responds on every surface (full function
    /// or redirect/refusal guidance), `(topic/DM)` = full function there
    /// with a General redirect, `(forum)`-free: reset is paced-everywhere
    /// with per-topic behavior inside topics (see description).
    pub(crate) const MENU_COMMANDS: &[(&str, &str)] = &[
        ("start", "how to drive agents from here"),
        ("agents", "open control panel (spaces + agents)"),
        ("spawn", "spawn a new agent: /spawn <kind> [space]"),
        ("space", "new space + shell topic"),
        ("model", "current model + free-Zen picker (topic/DM)"),
        ("quit", "drop the agent to a shell (topic/DM)"),
        ("kill", "close the pane completely (topic/DM)"),
        ("shell", "open a fresh shell pane"),
        ("pane", "shell pane that stays here (optional space)"),
        ("split", "sibling shell pane (topic/DM)"),
        (
            "read",
            "recent output: this topic, or focus/reply/sole in DM (topic/DM)",
        ),
        ("output", "alias of /read with line count (topic/DM)"),
        (
            "status",
            "agent card: this topic, or focus/reply/sole in DM (topic/DM)",
        ),
        ("history", "recent prompts you sent (topic/DM)"),
        ("cancel", "abort pending prompts / keys-mode"),
        ("transient", "working message: keep or auto-remove on final"),
        ("reset", "reset topics (paced all; per-topic inside topics)"),
        ("card", "re-post question + buttons (topic/DM)"),
        ("esc", "guarded Esc dismiss, blocked-only (topic/DM)"),
        (
            "keys",
            "send raw keys: `/keys y enter` here, `/keys <pane> ...` in DM (topic/DM)",
        ),
        ("dinle", "Fleet voice notes, optionally by ID (primary DM)"),
        ("liste", "pending Fleet decisions (primary DM)"),
        ("help", "how to drive agents from here"),
    ];

    pub async fn set_my_commands(&self) -> Res<()> {
        let commands: Vec<Value> = TelegramClient::MENU_COMMANDS
            .iter()
            .map(|(command, description)| json!({"command": command, "description": description}))
            .collect();
        self.call(
            "setMyCommands",
            json!({"commands": commands}),
            Duration::from_secs(15),
        )
        .await?;
        Ok(())
    }

    /// Best-effort message delete (working-card retire after the final
    /// lands): true when gone. Single attempt, failures stay silent —
    /// the caller falls back to folding the card in place, so a lost
    /// delete right never strands a frozen "working…" corpse.
    pub async fn delete_msg(&self, chat_id: i64, message_id: i64) -> bool {
        match self
            .call(
                "deleteMessage",
                json!({"chat_id": chat_id, "message_id": message_id}),
                Duration::from_secs(10),
            )
            .await
        {
            Ok(_) => true,
            Err(e) => {
                eprintln!("deleteMessage failed: {}", self.redact(&e.to_string()));
                false
            }
        }
    }

    /// True when a Telegram error means the token is dead (revoked/
    /// invalid), never a transient fault. Matches the `Unauthorized`
    /// description Telegram sends for bad tokens and the bare `Not Found`
    /// body it sends for a deleted/revoked token (HTTP 404). The bare
    /// match is deliberate: contextual "…not found" (message/thread/chat
    /// corpses) must never FATAL-exit a healthy daemon into a stop.
    pub(crate) fn is_unauthorized(msg: &str) -> bool {
        if msg.starts_with("telegram http ") {
            // StatusCode Display injects the reason phrase into every
            // wrapper (`401 Unauthorized: …` / `404 Not Found: …`) — a
            // proxy 401/404 must never FATAL-exit a healthy daemon.
            // The `service unavailable` shield only ever wraps bodies
            // that LACKED the markers (client.rs call: 5xx/429, text
            // read faults, and non-JSON bodies without them) — skip
            // those outright. A body-preserved marker without the
            // shield is a genuine token-death shape.
            if msg.contains("service unavailable") {
                return false;
            }
            let low = msg.to_lowercase();
            return low.contains("unauthorized") || low.contains("not found");
        }
        msg.contains("Unauthorized") || msg.contains("unauthorized") || msg.trim() == "Not Found"
    }
    /// Fire-and-forget menu registration: the menu persists server-side
    /// once set, so a blip at boot must not fail the boot (fail-dead =
    /// launchd crash-loop for the whole outage). Boot continues
    /// immediately; this converges in the background with capped backoff.
    /// A 401/Unauthorized or 404/Not Found is a dead token, not dead
    /// net: log FATAL and stop (retrying a certain-death forever only
    /// burns log) — but never exit: that would skip the offset flush
    /// and replay recent messages as duplicate submits on reboot.
    /// Fix .env + restart.
    pub fn spawn_menu_sync(self) {
        tokio::spawn(async move {
            let mut wait = 5u64;
            loop {
                match self.set_my_commands().await {
                    Ok(()) => break,
                    Err(e) => {
                        let msg = self.redact(&e.to_string());
                        if Self::is_unauthorized(&msg) {
                            eprintln!(
                                "[telegram] FATAL: setMyCommands unauthorized/not-found — token invalid, fix .env + restart ({msg})"
                            );
                            break;
                        }
                        // Redact: error text can carry the token in URL form.
                        eprintln!("[telegram] setMyCommands failed, retry in {wait}s: {msg}");
                        // Honor flood-wait within the sleep cap: Telegram's
                        // `retry after N` can exceed the fixed backoff —
                        // re-hitting early only extends the flood. Over-cap
                        // waits fail fast to the exponential backoff (never
                        // stall the boot menu for days).
                        let pause = match Self::retry_after(&msg) {
                            Some(d) if !Self::flood_wait_exceeds_cap(d) => {
                                d.max(Duration::from_secs(wait))
                            }
                            _ => Duration::from_secs(wait),
                        };
                        tokio::time::sleep(pause).await;
                        wait = (wait * 2).min(300);
                    }
                }
            }
        });
    }

    /// Download a Telegram file (photo `file_path` from `getFile`).
    /// Split to `client_file` (500-line file limit).
    pub async fn download_file(&self, file_path: &str) -> Res<Vec<u8>> {
        self.download_file_impl(file_path).await
    }
}

/// Send-stage transport verdict (pure for tests): connect, timeout,
/// mid-request (`is_request` — connected then reset while sending), and
/// HTTP 5xx are transient; every other reqwest fault fails fast.
pub(crate) fn send_stage_transient(e: &reqwest::Error) -> bool {
    e.is_connect()
        || e.is_timeout()
        || e.is_request()
        || e.status().map(|s| s.is_server_error()).unwrap_or(false)
}

#[path = "client_file.rs"]
mod file;

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
