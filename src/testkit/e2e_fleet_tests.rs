use super::{Harness, OWNER};
use crate::fleet::Fleet;
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

const QUESTION: &str = "rep-example · Which one?";
const OPTION: &str = "Second; with spaces";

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
                "answers": {},
            })
            .to_string(),
        )
        .unwrap();
        fixture.make_cli();
        fixture
    }

    fn make_cli(&self) {
        let binary = self.0.join("fleet");
        fs::write(
            &binary,
            r#"#!/bin/sh
test "$(pwd -P)" = "$(cd "$FLEET_ROOT" && pwd -P)" || exit 1
case "$1:$2:$3" in
  reports:api:load_report)
    cat > request.json
    cat report.json
    ;;
  report:answer:*|report:reply:*)
    if test -f fail-write; then
      echo "internal diagnostic" >&2
      exit 1
    fi
    printf '%s\000' "$@" >> writes
    ;;
  *) exit 1 ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(binary, fs::Permissions::from_mode(0o700)).unwrap();
    }

    async fn harness(&self) -> Harness {
        Harness::start_with_config(|cfg| {
            cfg.fleet = Some(Fleet::new(self.0.clone(), self.0.join("fleet")));
        })
        .await
    }

    fn writes(&self) -> Vec<String> {
        fs::read_to_string(self.0.join("writes"))
            .unwrap_or_default()
            .split_terminator('\0')
            .map(str::to_owned)
            .collect()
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

#[tokio::test]
async fn fleet_option_records_owner_choice_and_removes_buttons() {
    let fleet = FleetFixture::new();
    let h = fleet.harness().await;
    let rejected = tap(&h, "non-owner", OWNER + 1, OPTION).await;
    assert_eq!(callback_text(&h, &rejected), "Only a bot owner can answer.");
    assert!(fleet.writes().is_empty());
    assert!(h.calls("editMessageReplyMarkup").is_empty());

    let accepted = tap(&h, "owner", OWNER, OPTION).await;
    assert_eq!(callback_text(&h, &accepted), "Fleet answer saved.");
    assert_eq!(
        fleet.writes(),
        ["report", "answer", "rep-example", "scope", OPTION]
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

    let report_path = fleet.0.join("report.json");
    let mut report: Value = serde_json::from_slice(&fs::read(&report_path).unwrap()).unwrap();
    report["answers"]["scope"] = json!(OPTION);
    fs::write(report_path, report.to_string()).unwrap();
    let replay = tap(&h, "replay", OWNER, OPTION).await;
    assert_eq!(callback_text(&h, &replay), "Fleet answer saved.");
    assert_eq!(
        fleet.writes(),
        ["report", "answer", "rep-example", "scope", OPTION]
    );
}

#[tokio::test]
async fn fleet_option_rejects_changed_buttons_and_recovers_after_cli_failure() {
    let fleet = FleetFixture::new();
    let h = fleet.harness().await;
    let stale = tap(&h, "changed-option", OWNER, "Old option").await;
    assert_eq!(callback_text(&h, &stale), "Couldn't save Fleet answer.");
    assert!(fleet.writes().is_empty());

    fs::write(fleet.0.join("fail-write"), "").unwrap();
    let error = tap(&h, "cli-error", OWNER, OPTION).await;
    assert_eq!(callback_text(&h, &error), "Couldn't save Fleet answer.");
    assert!(fleet.writes().is_empty());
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
    let h = fleet.harness().await;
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
    assert!(fleet.writes().is_empty());
    assert!(h.sends().is_empty());

    let too_long = "ş".repeat(4001);
    h.update(reply(&too_long)).await;
    assert!(fleet.writes().is_empty());
    assert_eq!(
        h.sends()[0].text(),
        "Fleet replies must be 1–4000 characters."
    );

    let body = format!("{}\nSon", "ş".repeat(3996));
    h.update(reply(&body)).await;
    assert_eq!(fleet.writes(), ["report", "reply", "rep-example", &body]);
    assert_eq!(h.sends()[1].text(), "✓ Fleet reply saved.");
    assert_eq!(h.sends()[1].body["message_thread_id"], h.thread);
    assert!(h.herdr.calls().is_empty());
}
