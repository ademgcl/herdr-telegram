//! Real update router, fake Telegram and Herdr. No production state.
use super::{Harness, OWNER};
use crate::{compact::Compact, notifier::observe_status};
use serde_json::json;

// The fake agent.list returns one pane independently of the per-case forum id.
const PANE: &str = "w1:p1";

async fn tap(h: &Harness, owner: i64, thread: i64, mid: i64, action: &str) {
    h.raw(json!({"callback_query":{
        "id":"compact-test","from":{"id":owner},"data":format!("C:{action}"),
        "message":{"chat":{"id":h.chat},"date":1,"message_thread_id":thread,"message_id":mid}
    }}))
    .await;
}

#[tokio::test]
async fn compact_reuses_hubs_and_panel_then_opens_only_the_selected_chat() {
    let h = Harness::start_with_config(|cfg| cfg.compact = true).await;
    let c = h.s.compact.as_ref().unwrap();
    c.tick(&h.s).await;
    let topics = h.calls("createForumTopic");
    assert_eq!(topics.len(), 3);
    let initial = h.sends();
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].body["disable_notification"], true);
    let home = initial[0].body["message_thread_id"].as_i64().unwrap();
    let mid = initial[0].sent_id();
    assert!(initial[0].body.to_string().contains("C:ws:w1"));
    let recovered = Compact::new(h.chat);
    recovered.tick(&h.s).await;
    assert_eq!(h.sends().len(), 1);
    assert_eq!(h.edits().last().unwrap().message_id(), mid);
    for status in ["idle", "working", "working"] {
        h.herdr.set_status(status);
        observe_status(&h.s, PANE, status, true, "test").await;
    }
    let open = format!("open:{}", PANE);
    tap(&h, OWNER, home, mid, &open).await;
    tap(&h, OWNER, home, mid, "ws:w1").await;
    assert!(
        h.edits()
            .last()
            .unwrap()
            .body
            .to_string()
            .contains(&format!("C:agent:{}", PANE))
    );
    tap(&h, OWNER, home, mid, &format!("agent:{}", PANE)).await;
    assert!(
        h.edits()
            .last()
            .unwrap()
            .body
            .to_string()
            .contains(&format!("C:{open}"))
    );
    tap(&h, OWNER + 1, home, mid, &open).await;
    tap(&h, OWNER, home + 1, mid, &open).await;
    tap(&h, OWNER, home, mid + 1, &open).await;
    assert_eq!(h.calls("createForumTopic").len(), 3);
    tap(&h, OWNER, home, mid, &open).await;
    tap(&h, OWNER, home, mid, &open).await;
    assert_eq!(h.calls("createForumTopic").len(), 4);
    let thread = h.s.topics.storage.get_thread(PANE).unwrap();
    assert!(!c.hub(thread));
    let now = std::time::Instant::now();
    c.archive_idle(&h.s, now).await;
    h.herdr.set_status("idle");
    c.archive_idle(&h.s, now).await;
    c.archive_idle(&h.s, now + std::time::Duration::from_secs(899))
        .await;
    assert!(h.calls("closeForumTopic").is_empty());
    c.archive_idle(&h.s, now + std::time::Duration::from_secs(900))
        .await;
    assert_eq!(h.calls("closeForumTopic").len(), 1);
    assert!(h.calls("deleteForumTopic").is_empty());
    assert!(h.s.topics.all_mappings().is_empty());
}

#[tokio::test]
async fn compact_decisions_errors_and_silent_digest_use_distinct_topics() {
    let h = Harness::start_with_config(|cfg| cfg.compact = true).await;
    let c = h.s.compact.as_ref().unwrap();
    c.tick(&h.s).await;
    let decisions = h.s.decision_thread(PANE).unwrap();
    h.herdr.set_screen(&[
        "Choose an option",
        "❯ 1. Continue",
        "  2. Stop",
        "Enter to select",
    ]);
    h.herdr.set_status("blocked");
    observe_status(&h.s, PANE, "blocked", true, "seed").await;
    let card = h.sends().last().unwrap().clone();
    assert_eq!(card.body["message_thread_id"], decisions);
    assert!(card.text().contains(PANE));
    assert!(card.body["reply_markup"]["inline_keyboard"].is_array());
    c.error(&h.s, PANE).await;
    c.error(&h.s, PANE).await;
    assert_eq!(h.sends().len(), 3);
    assert_eq!(h.sends()[2].body["message_thread_id"], decisions);
    h.herdr.set_status("idle");
    c.completed(PANE);
    c.completed(PANE);
    c.tick(&h.s).await;
    c.tick(&h.s).await;
    let messages = h.sends();
    assert_eq!(messages.len(), 4);
    let digest = &messages[3];
    assert!(digest.text().contains("Tamamlanan işler · 1"));
    assert_eq!(digest.body["disable_notification"], true);
    assert_ne!(digest.body["message_thread_id"], decisions);
    assert_ne!(
        digest.body["message_thread_id"],
        messages[0].body["message_thread_id"]
    );
    assert_eq!(h.calls("createForumTopic").len(), 3);
    assert!(h.s.topics.all_mappings().is_empty());
}

#[tokio::test]
async fn compact_respects_workspace_exclusions_and_refuses_bulk_reset() {
    let h = Harness::start_with_config(|cfg| {
        cfg.compact = true;
        cfg.skip_workspaces = crate::herdr::workspace_filter::WorkspaceFilter::parse("main");
    })
    .await;
    let c = h.s.compact.as_ref().unwrap();
    c.tick(&h.s).await;
    let panel = h.sends()[0].clone();
    assert!(panel.text().contains("0 ajan"));
    assert!(!panel.body.to_string().contains("C:ws:w1"));
    let th = panel.body["message_thread_id"].as_i64().unwrap();
    for action in ["agent", "open"] {
        tap(
            &h,
            OWNER,
            th,
            panel.sent_id(),
            &format!("{action}:{}", PANE),
        )
        .await;
    }
    h.update(h.message(json!({"message_thread_id":th,"text":"/agents"})))
        .await;
    assert_eq!(h.sends().len(), 1);
    c.completed(PANE);
    c.tick(&h.s).await;
    assert_eq!(h.sends().len(), 1);
    crate::handlers::reset::run_paced_reset(&h.s, h.chat, None).await;
    assert_eq!(h.calls("createForumTopic").len(), 3);
    assert!(h.calls("deleteForumTopic").is_empty());
    assert!(h.edits().iter().all(|m| !m.body.to_string().contains(PANE)));
}

#[tokio::test]
async fn compact_replaces_a_deleted_panel_without_creating_more_topics() {
    let h = Harness::start_with_config(|cfg| cfg.compact = true).await;
    let c = h.s.compact.as_ref().unwrap();
    c.tick(&h.s).await;
    h.fault("editMessageText", "Bad Request: message to edit not found");
    c.tick(&h.s).await;
    assert_eq!(h.sends().len(), 2);
    c.tick(&h.s).await;
    assert_eq!(
        h.edits().last().unwrap().message_id(),
        h.sends()[1].sent_id()
    );
    assert_eq!(h.calls("createForumTopic").len(), 3);
}
