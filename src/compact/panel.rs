//! One shared, paginated message. Callback payloads carry stable IDs, never row offsets.
use super::{Compact, DECISIONS, HOME, REPORTS};
use crate::{
    state::AppState,
    types::{Res, mask_home},
    ui::{self, btn, btn_label},
};
use serde_json::{Value, json};

const SIZE: usize = 8;

fn page_buttons(kb: &mut Vec<Vec<Value>>, items: Vec<Value>, view: &str, page: usize) {
    let page = page.min(items.len().saturating_sub(1) / SIZE);
    let start = page * SIZE;
    let more = items.len() > start + SIZE;
    kb.extend(
        items
            .into_iter()
            .skip(start)
            .take(SIZE)
            .map(|item| vec![item]),
    );
    let mut nav = vec![];
    if page > 0 {
        nav.push(btn("‹ Önceki", &format!("C:{}:{view}", page - 1)))
    }
    if more {
        nav.push(btn("Sonraki ›", &format!("C:{}:{view}", page + 1)))
    }
    if !nav.is_empty() {
        kb.push(nav)
    }
}

pub(super) async fn view(
    c: &Compact,
    s: &AppState,
    chat: i64,
    action: &str,
) -> Res<(String, Value)> {
    let (spaces, mut rows) = tokio::try_join!(s.visible_workspaces(), s.visible_agents())?;
    if !action.ends_with("home") {
        use crate::herdr::labels::{pane_facts, tab_labels};
        if let (Ok(facts), Ok(tabs)) =
            tokio::join!(pane_facts(&s.cfg.socket), tab_labels(&s.cfg.socket))
        {
            for row in &mut rows {
                if let Some(f) = facts.get(&row.pane).filter(|f| f.ws == row.ws)
                    && let Some(name) = f
                        .label
                        .as_ref()
                        .or_else(|| tabs.get(&f.tab_id))
                        .filter(|name| !name.is_empty())
                {
                    row.title.clone_from(name);
                }
            }
        }
    }
    rows.sort_by(|a, b| (&a.ws, &a.pane).cmp(&(&b.ws, &b.pane)));
    let (page, view) = action
        .split_once(':')
        .and_then(|(n, v)| Some((n.parse().ok()?, v)))
        .unwrap_or((0, action));
    let mut kb = vec![];
    let count = |statuses: &[&str]| {
        rows.iter()
            .filter(|r| statuses.contains(&r.status.as_str()))
            .count()
    };
    let mut text = format!(
        "{HOME}   ·   {} ajan\n\n🟢 {} çalışıyor    🔴 {} karar bekliyor\n⚪ {} boşta    ⚠️ {} hata",
        rows.len(),
        count(&["working"]),
        count(&["blocked"]),
        count(&["idle", "done"]),
        count(&["error", "failed"])
    );
    if let Some(row) = view
        .strip_prefix("agent:")
        .and_then(|p| rows.iter().find(|r| r.pane == p))
    {
        let space = ui::ws_label(&spaces, &row.ws);
        text = ui::build_identity_card_text(
            &row.kind,
            &row.pane,
            space,
            &row.status,
            Some(&row.title),
            None,
        );
        if let Some(th) = s.topics.storage.get_thread(&row.pane) {
            if let Some(url) = ui::topic_link(chat, th) {
                kb.push(vec![ui::url_btn("💬 Sohbete git", &url)])
            } else {
                text.push_str(&format!("\nSohbet #{th}"))
            }
        } else {
            kb.push(vec![btn("💬 Sohbet aç", &format!("C:open:{}", row.pane))]);
        }
        kb.push(vec![btn("‹ Projeye dön", &format!("C:ws:{}", row.ws))]);
    } else if view == "agents" || view == "blocked" || view.starts_with("ws:") {
        let ws = view.strip_prefix("ws:");
        let items = rows
            .iter()
            .filter(|r| {
                ws.is_none_or(|id| id == r.ws) && (view != "blocked" || r.status == "blocked")
            })
            .map(|r| {
                let label = if r.title.trim().is_empty() {
                    &r.kind
                } else {
                    &r.title
                };
                btn(
                    btn_label(&format!(
                        "{} {} · {}",
                        ui::emoji(&r.status),
                        r.pane,
                        mask_home(label)
                    )),
                    &format!("C:agent:{}", r.pane),
                )
            })
            .collect::<Vec<_>>();
        let title = ws
            .map(|id| ui::ws_label(&spaces, id))
            .unwrap_or(if view == "blocked" {
                "Kararlar"
            } else {
                "Ajanlar"
            });
        text.push_str(&format!("\n\n{} · {}", mask_home(title), items.len()));
        page_buttons(&mut kb, items, view, page);
    } else {
        let items = spaces
            .iter()
            .filter_map(|ws| {
                let n = rows.iter().filter(|r| r.ws == ws.id).count();
                (n > 0).then(|| {
                    btn(
                        btn_label(&format!("📁 {n} · {}", mask_home(&ws.label))),
                        &format!("C:ws:{}", ws.id),
                    )
                })
            })
            .collect();
        page_buttons(&mut kb, items, "home", page);
        kb.push(vec![
            btn("Kararlar", "C:blocked"),
            btn("Ajanlar", "C:agents"),
        ]);
        let links = [DECISIONS, REPORTS]
            .iter()
            .filter_map(|k| c.link(chat, k))
            .collect::<Vec<_>>();
        if !links.is_empty() {
            kb.push(links)
        }
        if s.cfg.fleet.as_ref().is_some_and(|f| f.chat.is_some()) {
            kb.push(vec![
                btn("Liste · DM", "C:list"),
                btn("🎧 Dinle · DM", "C:listen"),
            ]);
        }
    }
    let mut footer = vec![btn("↻ Yenile", "C:refresh")];
    if view != "home" {
        footer.insert(0, btn("⌂ Ana ekran", "C:home"))
    }
    kb.push(footer);
    Ok((text, json!(kb)))
}

#[test]
fn hundreds_of_agents_have_bounded_pages_and_stable_targets() {
    let items = (0..240)
        .map(|n| btn(format!("agent {n}"), &format!("C:agent:w1:p{n}")))
        .collect::<Vec<_>>();
    let mut kb = vec![];
    page_buttons(&mut kb, items.clone(), "ws:w1", 12);
    assert_eq!(kb.len(), 9);
    assert_eq!(kb[0][0]["callback_data"], "C:agent:w1:p96");
    assert_eq!(kb[8][0]["callback_data"], "C:11:ws:w1");
    assert_eq!(kb[8][1]["callback_data"], "C:13:ws:w1");
    kb.clear();
    page_buttons(&mut kb, items, "ws:w1", usize::MAX);
    assert_eq!(kb[7][0]["callback_data"], "C:agent:w1:p239");
    assert_eq!(kb.last().unwrap().len(), 1);
}
