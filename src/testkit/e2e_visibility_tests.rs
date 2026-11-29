use super::Harness;
use crate::{
    herdr::workspace_filter::WorkspaceFilter,
    jobs::report::report_done_mid,
    notifier::{observe_status, reconcile},
};
use serde_json::json;

#[tokio::test]
async fn workspace_exclusion_blocks_watchdog_events_and_stored_topic_delivery() {
    let h = Harness::start_with_config(|cfg| {
        cfg.skip_workspaces = WorkspaceFilter::parse(" , main , main-extra, ");
    })
    .await;
    let pane = "w1:p1";
    h.herdr.set_status("blocked");
    h.herdr
        .set_screen(&["Private pane output", "Error: invalid API key"]);

    reconcile(&h.s, false, "watchdog").await;
    assert!(!h.s.topics.all_mappings().contains_key(pane));

    // A topic and a job can predate the exclusion. Neither is proof
    // that the workspace is still eligible for Telegram delivery.
    h.s.topics.storage.insert(pane.into(), h.thread);
    h.s.topics.storage.set_title(pane, "old topic");
    h.s.status
        .lock()
        .await
        .insert(pane.into(), "working".into());
    reconcile(&h.s, false, "watchdog").await;
    observe_status(&h.s, pane, "blocked", false, "event").await;
    h.say("/card").await;
    assert_eq!(
        report_done_mid(&h.s, h.chat, Some(h.thread), pane, "Private answer").await,
        None
    );
    for method in [
        "createForumTopic",
        "editForumTopic",
        "sendMessage",
        "editMessageText",
    ] {
        assert!(h.calls(method).is_empty(), "{method}");
    }
    assert!(!h.herdr.calls().iter().any(|method| method == "agent.read"));

    *h.herdr.workspaces.lock().unwrap() = json!({});
    assert!(!h.s.pane_visible(pane).await);
    *h.herdr.workspaces.lock().unwrap() = json!({
        "workspaces": [{"workspace_id": "w1", "label": "main-other"}]
    });
    assert!(h.s.pane_visible(pane).await);
    assert!(
        report_done_mid(&h.s, h.chat, Some(h.thread), pane, "Visible answer")
            .await
            .is_some()
    );
}
