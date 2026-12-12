use super::{
    Harness, OWNER,
    fleet_dashboard_fake::{FakeDashboard, Request},
};
use crate::fleet::Fleet;
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

const QUESTION: &str = "rep-example · Which one?";
const OPTION: &str = "Second; with spaces";
const FIRST_TOKEN: &str = "fixture-first";
const ROTATED_TOKEN: &str = "fixture-rotated";

struct FleetFixture(std::path::PathBuf);

impl FleetFixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "tg-fleet-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        let state = dir.join(".fleet/state");
        fs::create_dir_all(&state).unwrap();
        fs::write(
            state.join("telegram-reports.json"),
            r#"{"21":"rep-example"}"#,
        )
        .unwrap();
        let fixture = Self(dir);
        fs::write(
            fixture.0.join("report.json"),
            json!({
                "id": "rep-example",
                "asks": [{"id": "q0", "text": "A different question?", "options": ["Only"]},
                         {"id": "scope", "text": "Which one?", "options": ["First", OPTION]}],
                "state": [],
            })
            .to_string(),
        )
        .unwrap();
        fixture.set_token(FIRST_TOKEN);
        fixture.make_cli();
        fixture
    }

    fn make_cli(&self) {
        let binary = self.0.join("fleet");
        fs::write(
            &binary,
            r#"#!/bin/sh
test "$(pwd -P)" = "$(cd "$FLEET_ROOT" && pwd -P)" || exit 1
case "$*" in
  "reports api list_reports") cat > list-request.json; cat list.json; exit ;;
  "report speak "*' --telegram') echo "$*" >> spoken; exit ;;
  "reports api load_report") ;;
  *) exit 1 ;;
esac
cat > request.json
cat report.json
"#,
        )
        .unwrap();
        fs::set_permissions(binary, fs::Permissions::from_mode(0o700)).unwrap();
    }

    async fn harness(&self) -> (Harness, Arc<FakeDashboard>) {
        self.configured(|_| {}).await
    }

    async fn configured(
        &self,
        setup: impl FnOnce(&mut crate::config::Cfg),
    ) -> (Harness, Arc<FakeDashboard>) {
        let (dashboard, url) = FakeDashboard::start().await;
        let h = Harness::start_with_config(|cfg| {
            cfg.fleet = Some(Fleet::new(
                self.0.clone(),
                self.0.join("fleet"),
                Some(OWNER),
                url,
                self.0.join("board.token"),
            ));
            setup(cfg);
        })
        .await;
        (h, dashboard)
    }

    fn set_token(&self, token: &str) {
        fs::write(self.0.join("board.token"), format!("{token}\n")).unwrap();
    }

    fn set_answer_author(&self, who: &str) {
        let path = self.0.join("report.json");
        let mut report: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        report["state"] = json!([{"type": "answer", "ask": "scope", "option": OPTION, "who": who}]);
        fs::write(path, report.to_string()).unwrap();
    }
}

impl Drop for FleetFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

async fn tap(h: &Harness, name: &str, from: i64, option: &str) -> String {
    let id = format!("fleet-case-{}-{name}", h.chat);
    h.raw(json!({"callback_query": {
        "id": id,
        "from": {"id": from},
        "data": "fr:21:1:1",
        "message": {
            "message_id": 99,
            "date": 1,
            "chat": {"id": h.chat, "type": "supergroup"},
            "text": QUESTION,
            "reply_markup": {"inline_keyboard": [[{"text": option, "callback_data": "fr:21:1:1"}]]},
        },
    }}))
    .await;
    id
}

fn callback_text(h: &Harness, id: &str) -> String {
    h.tg.calls
        .lock()
        .unwrap()
        .iter()
        .find(|call| call.method == "answerCallbackQuery" && call.body["callback_query_id"] == id)
        .map(|call| call.text())
        .expect("callback acknowledgement")
}

fn assert_post(request: &Request, action: &str, token: &str, body: Value) {
    assert_eq!(request.method, "POST");
    assert_eq!(request.path, format!("/api/reports/rep-example/{action}"));
    assert_eq!(request.headers["x-fleet-action"], "1");
    assert_eq!(request.headers["content-type"], "application/json");
    assert_eq!(request.headers["cookie"], format!("fleet_t={token}"));
    assert!(!request.headers.contains_key("origin"));
    assert_eq!(request.body, body);
}

#[tokio::test]
async fn fleet_option_records_owner_choice_and_removes_buttons() {
    let fleet = FleetFixture::new();
    let (h, dashboard) = fleet.harness().await;
    let rejected = tap(&h, "non-owner", OWNER + 1, OPTION).await;
    assert_eq!(callback_text(&h, &rejected), "Only a bot owner can answer.");
    assert!(dashboard.requests().is_empty());
    assert!(h.calls("editMessageReplyMarkup").is_empty());

    fleet.set_answer_author("coordinator");
    let accepted = tap(&h, "owner", OWNER, OPTION).await;
    assert_eq!(callback_text(&h, &accepted), "Fleet answer saved.");
    let posts = dashboard.requests();
    assert_eq!(posts.len(), 1);
    assert_post(
        &posts[0],
        "answer",
        FIRST_TOKEN,
        json!({"ask": "scope", "option": OPTION}),
    );
    let request: Value =
        serde_json::from_slice(&fs::read(fleet.0.join("request.json")).unwrap()).unwrap();
    assert_eq!(
        request["root"].as_str().map(Path::new),
        Some(fleet.0.as_path())
    );
    assert_eq!(request["args"], json!(["rep-example", false]));
    let edits = h.calls("editMessageText");
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].text(), format!("{QUESTION}\n\n✓ {OPTION}"));
    assert_eq!(edits[0].body["reply_markup"]["inline_keyboard"], json!([]));
    assert!(h.herdr.calls().is_empty());

    fleet.set_answer_author("you");
    let replay = tap(&h, "replay", OWNER, OPTION).await;
    assert_eq!(callback_text(&h, &replay), "Fleet answer saved.");
    assert_eq!(dashboard.requests().len(), 1);
}

#[tokio::test]
async fn fleet_option_rejects_changed_buttons_and_restores_them_after_write_failure() {
    let fleet = FleetFixture::new();
    let (h, dashboard) = fleet.harness().await;
    let stale = tap(&h, "changed-option", OWNER, "Old option").await;
    assert_eq!(callback_text(&h, &stale), "Couldn't save Fleet answer.");
    assert!(dashboard.requests().is_empty());

    // Neither HTTP 200 without confirmation nor a non-200 response counts.
    dashboard.respond(200, json!({"ok": false, "out": FIRST_TOKEN}));
    let refused = tap(&h, "failed-write", OWNER, OPTION).await;
    assert_eq!(callback_text(&h, &refused), "Couldn't save Fleet answer.");
    dashboard.respond(401, json!({"ok": true, "out": FIRST_TOKEN}));
    let unauthorized = tap(&h, "unauthorized", OWNER, OPTION).await;
    assert_eq!(
        callback_text(&h, &unauthorized),
        "Couldn't save Fleet answer."
    );
    assert_eq!(dashboard.requests().len(), 2);
    assert!(h.calls("editMessageText").is_empty());
    let markup = h.calls("editMessageReplyMarkup");
    assert_eq!(
        markup.last().unwrap().body["reply_markup"]["inline_keyboard"][0][0]["text"],
        OPTION
    );
}

#[tokio::test]
async fn fleet_reply_records_owner_text_and_checks_character_limit() {
    let fleet = FleetFixture::new();
    let (h, dashboard) = fleet.harness().await;
    let answered = format!("{QUESTION}\n\n✓ {OPTION}");
    let reply = |text: &str| {
        h.message(json!({
            "reply_to_message": {"text": answered, "from": {"is_bot": true}},
            "text": text,
        }))
    };

    let mut outsider = reply("Do not record");
    outsider["from"]["id"] = json!(OWNER + 1);
    h.update(outsider).await;
    assert!(dashboard.requests().is_empty());
    assert!(h.sends().is_empty());

    let too_long = "ş".repeat(4001);
    h.update(reply(&too_long)).await;
    assert!(dashboard.requests().is_empty());
    assert_eq!(
        h.sends()[0].text(),
        "Fleet replies must be 1–4000 characters."
    );

    let body = format!("{}\nSon", "ş".repeat(3996));
    h.update(reply(&body)).await;
    let posts = dashboard.requests();
    assert_eq!(posts.len(), 1);
    assert_post(&posts[0], "reply", FIRST_TOKEN, json!({"text": body}));
    assert_eq!(h.sends()[1].text(), "✓ Fleet reply saved.");
    assert_eq!(h.sends()[1].body["message_thread_id"], h.thread);
    assert!(h.herdr.calls().is_empty());

    fleet.set_token(ROTATED_TOKEN);
    h.update(reply("Follow-up")).await;
    let posts = dashboard.requests();
    assert_eq!(posts.len(), 2);
    assert_post(
        &posts[1],
        "reply",
        ROTATED_TOKEN,
        json!({"text": "Follow-up"}),
    );

    fs::remove_file(fleet.0.join("board.token")).unwrap();
    h.update(reply("Missing token")).await;
    assert_eq!(dashboard.requests().len(), 2);
    assert_eq!(
        h.sends().last().unwrap().text(),
        "Couldn't save Fleet reply."
    );
}

async fn dm(h: &Harness, from: i64, text: &str) {
    let mut msg = h.message(json!({"text": text}));
    msg["from"]["id"] = json!(from);
    msg["chat"] = json!({"id": from, "type":"private"});
    msg.as_object_mut().unwrap().remove("message_thread_id");
    h.update(msg).await;
    // The router acquires before spawning. Wait for the actual delivery, without sleeps.
    let gate = &h.s.cfg.fleet.as_ref().unwrap().delivery;
    let _done = tokio::time::timeout(std::time::Duration::from_secs(5), gate.acquire())
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn fleet_voice_only_primary_dm_and_visible_projects() {
    let fleet = FleetFixture::new();
    let (h, _) = fleet
        .configured(|cfg| {
            cfg.skip_workspaces = crate::herdr::workspace_filter::WorkspaceFilter::parse("blocked");
            let dm = cfg.forum.take().unwrap();
            cfg.owners.push(dm);
            cfg.fleet.as_mut().unwrap().chat = Some(dm);
        })
        .await;
    let config = fleet.0.join(".fleet/config.toml");
    fs::write(
        &config,
        r#"
[speech]
telegram_limit = 1
[[project]]
name = "visible"
workspaces = []
[[project]]
name = "hidden"
[[project]]
name = "hidden"
telegram_mirror = false
[[project]]
name = "alias"
workspaces = ["other", "blocked"]
[[project]]
name = "blocked"
"#,
    )
    .unwrap();
    let row = |id: &str, project: &str| {
        json!({"id":id,"project":project,"title":format!("Title {id}"),
        "open_asks":1,"archived":false,"obsolete":false})
    };
    let mut closed = row("closed", "visible");
    closed["open_asks"] = json!(0);
    let mut retired = row("retired", "visible");
    retired["archived"] = json!(true);
    let rows = json!([
        row("new", "visible"),
        row("old", "visible"),
        closed,
        retired,
        row("secret", "hidden"),
        row("skip", "alias"),
        row("direct", "blocked"),
        row("unknown", "missing")
    ]);
    fs::write(fleet.0.join("list.json"), rows.to_string()).unwrap();
    let spoken = fleet.0.join("spoken");
    for outsider in [OWNER + 1, OWNER] {
        dm(&h, outsider, "/liste").await;
        dm(&h, outsider, "bana at").await;
    }
    assert!(!fleet.0.join("list-request.json").exists());
    assert!(h.sends().is_empty());
    dm(&h, h.chat, "/liste").await;
    assert_eq!(h.sends()[0].text(), "old · Title old\nnew · Title new");
    for id in ["secret", "skip", "direct", "unknown", "../old"] {
        dm(&h, h.chat, &format!("/dinle {id}")).await;
        assert_eq!(h.sends().last().unwrap().text(), "rapor bulunamadı");
    }
    assert!(!spoken.exists());
    assert!(!fleet.0.join("request.json").exists());
    for (cmd, id) in [("bana at", "old"), ("/dinle", "old"), ("/dinle new", "new")] {
        fs::write(fleet.0.join("report.json"), row(id, "visible").to_string()).unwrap();
        dm(&h, h.chat, cmd).await;
    }
    let expected =
        "report speak old --telegram\nreport speak old --telegram\nreport speak new --telegram\n";
    assert_eq!(fs::read_to_string(&spoken).unwrap(), expected);
    fs::write(fleet.0.join("report.json"), row("new", "alias").to_string()).unwrap();
    dm(&h, h.chat, "/dinle new").await;
    fs::write(fleet.0.join("list.json"), "[]").unwrap();
    dm(&h, h.chat, "/dinle").await;
    assert_eq!(h.sends().last().unwrap().text(), "bekleyen karar yok");
    fs::write(&config, "[").unwrap();
    dm(&h, h.chat, "/liste").await;
    dm(&h, h.chat, "bana at").await;
    assert_eq!(fs::read_to_string(spoken).unwrap(), expected);
    assert_eq!(h.sends().len(), 10);
    assert!(
        h.sends()
            .iter()
            .skip(8)
            .all(|m| m.text() == "Fleet isteği tamamlanamadı.")
    );
}

#[tokio::test]
async fn compact_listen_uses_the_private_fleet_destination_only() {
    let f = FleetFixture::new();
    let (h, _) = f
        .configured(|cfg| {
            cfg.compact = true;
            cfg.owners.push(OWNER + 1);
        })
        .await;
    fs::write(f.0.join(".fleet/config.toml"), "[[project]]\nname='demo'\n").unwrap();
    let row = json!({"id":"decision","project":"demo","title":"Private decision","open_asks":1,"archived":false,"obsolete":false});
    fs::write(f.0.join("report.json"), row.to_string()).unwrap();
    fs::write(f.0.join("list.json"), json!([row]).to_string()).unwrap();
    let c = h.s.compact.as_ref().unwrap();
    c.tick(&h.s).await;
    let panel = h.sends()[0].clone();
    assert!(panel.body.to_string().contains("C:listen"));
    let th = panel.body["message_thread_id"].as_i64();
    let gate = &h.s.cfg.fleet.as_ref().unwrap().delivery;
    for from in [OWNER + 1, OWNER] {
        c.tap(&h.s, from, h.chat, th, panel.sent_id(), "listen")
            .await;
        let _done = tokio::time::timeout(std::time::Duration::from_secs(5), gate.acquire())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(f.0.join("spoken").exists(), from == OWNER);
    }
    assert_eq!(
        fs::read_to_string(f.0.join("spoken")).unwrap(),
        "report speak decision --telegram\n"
    );
    assert_eq!(h.sends().len(), 1);
    assert!(!panel.body.to_string().contains("Private decision"));
}
