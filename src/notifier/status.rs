//! Per-pane status observer: topic ensure, typing/cards on genuine
//! transitions, stall-episode bookkeeping. Silent mode ensures without
//! buzzing (boot seed); event-driven ensures pause during reset (the
//! reset lock gates topic writes; events skip entirely while it holds).
use crate::{
    handlers::dialog::refresh_blocked_card,
    herdr::client::{get_agent, list_workspaces, read_agent_output},
    jobs::segment::final_block,
    jobs::stream::{delta, join_trimmed},
    state::AppState,
    ui::ws_label,
};
use std::time::{Duration, Instant};

use super::POST_PROMPT_QUIET_SECS;

#[path = "status_flap.rs"]
mod flap;
use flap::{collapse_flap, should_anchor_baseline};

pub async fn observe_status(s: &AppState, pane: &str, new_status: &str, silent: bool, src: &str) {
    if s.pane_visible(pane).await {
        observe_visible_status(s, pane, new_status, silent, src).await;
    }
}

pub(super) async fn observe_visible_status(
    s: &AppState,
    pane: &str,
    new_status: &str,
    silent: bool,
    src: &str,
) {
    // Observation instant for debounce-style suppression: a final stamped
    // after this (during the RPCs below) makes our pre-RPC delta stale →
    // suppress instead of double-posting it.
    let observed_at = Instant::now();
    // Atomic status+last_change (lock order status→last_change, never
    // inverted anywhere — same pattern as torder→targets): concurrent
    // observes can't pair old from tick A with prev_change from tick B.
    // Time-bounded flap dedup (never forever-mute): the collapse verdict
    // runs BEFORE stamping, and a collapsed bounce leaves last_change
    // untouched — a perpetual fast flap goes quiet for at most one
    // FLAP window, then the next bounce lets through.
    let (old, collapsed) = {
        let mut st = s.status.lock().await;
        let mut lc = s.last_change.lock().await;
        let old = st.get(pane).cloned();
        let prev = lc.get(pane).copied();
        let collapsed = collapse_flap(old.as_deref(), new_status, prev);
        st.insert(pane.to_string(), new_status.to_string());
        if !collapsed && old.as_deref() != Some(new_status) {
            lc.insert(pane.to_string(), std::time::Instant::now());
        }
        (old, collapsed)
    };

    // Collapse rapid done <-> idle flap up front — before any fetch,
    // so oscillation never costs RPCs (see flap::collapse_flap).
    if collapsed {
        println!("[alert] collapsed {old:?}→{new_status} for {pane} ({src})");
        return;
    }

    // Leaving blocked behind — its dialog sig dies with the episode so
    // the next block episode always posts. Buttons posted for it come
    // off too (answered on the PC, dismissed, or typed on the box) —
    // unless a tap owns the card right now, which reconciles itself.
    if old.as_deref() == Some("blocked") && new_status != "blocked" {
        if s.block_held(pane).await {
            s.blocked_sig.lock().await.remove(pane);
        } else {
            crate::handlers::dialog::resolve_cards(s, pane).await;
        }
    }
    // NOTE: stall episodes are NOT cleared on leaving `working` anymore.
    // Opencode retries quota stalls internally while herdr samples
    // working↔idle flicker between retries — wiping the alert/stuck
    // timer on every flicker meant the 90s gate (and the 30-min remind)
    // never accumulated and quota stayed silent for hours. Episodes now
    // clear only after confirmed-clean reads (see limits.rs
    // LIMIT_CLEAR_MISSES) or pane death/shell flip, so flicker preserves
    // the episode instead of restarting it.

    // Agent identity, TTL-cached — shared by cards and alerts below.
    // Re-fetching on every status flicker cost ~10 `agent.get` a minute,
    // forever, for an answer that only changes on agent restart or tab
    // rename. The TTL self-heals within a minute, so there is no
    // invalidation wiring to get wrong.
    let info = cached_agent(s, pane).await;
    let (kind, ws_id, title) = match &info {
        Some(a) => (a.kind.clone(), a.ws.clone(), a.title.clone()),
        None => ("?".into(), "?".into(), String::new()),
    };
    let spaces = list_workspaces(&s.cfg.socket).await.unwrap_or_default();
    if !s.cfg.skip_workspaces.allows_workspace(&spaces, &ws_id) {
        return;
    }
    let raw_space = ws_label(&spaces, &ws_id);
    // Degraded `list_workspaces` guard (titles watchdog parity): an
    // unmapped id would render as the raw id (`[w8] …`) — skip the
    // prune+pin, never mint a stub on outage. Empty spaces with a real
    // ws is a failed read, not a real empty.
    let spaces_ok = spaces.iter().any(|w| w.id == ws_id);

    // The pane's topic exists (ensured silently — never notifies).
    // Skipped during reset: event-driven ensure must not instantly reopen
    // a topic deleted by reset and race delete/create. Memory
    // (status/last_change above) keeps updating. Skipped on unreadable
    // agent too: a blipped read must not write a "?" card over the live
    // one (fail-closed — the next tick retries with the real kind).
    // `kind != "?"` covers the Ok-with-missing-field shape as well
    // (`herdr/agents` defaults absent fields to "?" — same guard as
    // `sync_inner`'s no-mint rule).
    if let Some(c) = &s.compact
        && matches!(new_status, "error" | "failed")
        && old.as_deref() != Some(new_status)
        && !silent
    {
        c.error(s, pane).await;
    }
    if (!s.cfg.compact || s.topics.storage.get_thread(pane).is_some())
        && info.is_some()
        && kind != "?"
        && spaces_ok
        && !crate::handlers::reset::is_resetting()
    {
        // Pruned (human-deleted) topics retire the dialog: the mapping
        // is gone and the next ensure recreates card-less.
        if s.topics.sync_topic_prune(pane, &kind, raw_space).await.1 {
            crate::handlers::dialog::retire_dialog(s, pane).await;
        }

        if let Some(forum) = s.cfg.forum {
            let branch = info.as_ref().and_then(|a| a.branch.as_deref());
            let title_opt = if title.trim().is_empty() {
                None
            } else {
                Some(title.as_str())
            };
            let card = crate::ui::build_identity_card_text(
                &kind, pane, raw_space, new_status, title_opt, branch,
            );
            // Pin edit/mint lives in `pin_sync` (500-line file limit).
            super::pin_sync::sync_identity_pin(s, pane, forum, &card).await;
        }
    }

    // F11: writing/typing indicator & F1: reopen topic when working.
    // A job-owned pane keeps its task across settled samples (the
    // watcher stops it at retire): stopping here would kill mid-job
    // typing on every idle sample between turns.
    if new_status == "working" {
        if !crate::handlers::reset::is_resetting() {
            // Pruned (human-deleted) topics retire the dialog here too:
            // the working pane's next blocked episode must post fresh.
            if let Some(p) = s.topics.reopen_topic(pane).await {
                crate::handlers::dialog::retire_dialog(s, &p).await;
            }
            s.start_typing(pane).await;
        }
    } else {
        // Shell-aware: a shell settle (pending-owned, no job) must keep
        // its indicator across these samples.
        s.stop_shell_typing(pane).await;
    }

    // Single jobs snapshot for the whole observe (blocked repeat,
    // blocked transition, and job-owned early-return below all reuse
    // it): a job appearing mid-observe races the watcher's finalize
    // into a double-card, mitigated by settle_check's re-check +
    // last_done (documented TOCTOU, not closed).
    let job_owned = s.job_live(pane).await;

    // Boot seed (split to `status_seed`, 500-line file limit).
    if silent {
        super::status_seed::seed_blocked_card(s, pane, old.as_deref(), new_status).await;
        return;
    }
    if old.as_deref() == Some(new_status) {
        // Same status twice — except blocked: consecutive dialogs turn
        // over with NO transition (allow → confirm), so content, not the
        // transition, decides whether a card is due (job_owned from the
        // single snapshot above).
        if new_status == "blocked" && !job_owned {
            refresh_blocked_card(s, pane).await;
        }
        return;
    }

    // A prompt job owns this pane — covered by its watcher (kept here too
    // for the transition path below, mirroring the repeat path above).
    if new_status == "blocked" && !job_owned {
        refresh_blocked_card(s, pane).await;
        return;
    }

    let is_attention = matches!(new_status, "blocked" | "done" | "idle");
    if !is_attention {
        return;
    }

    // Fresh screen vs the seen baseline. First sight extracts from the
    // whole screen — this only runs on a real transition, so the last
    // segment is freshly completed work.
    let screen: Vec<String> = read_agent_output(&s.cfg.socket, pane, 80)
        .await
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim_end().to_string())
        .collect();
    let base = s.seen.lock().await.get(pane).cloned().unwrap_or_default();
    let source: Vec<String> = if base.is_empty() {
        screen.clone()
    } else {
        delta(&screen, &base).to_vec()
    };
    let fresh_body = join_trimmed(&final_block(&source, ""));

    // Re-entered an agent in a shelled pane: the user did it by hand in
    // the topic, so a bare flip needs no announcement — but genuine fresh
    // output after the re-enter still buzzes. Blocked still surfaces.
    if old.as_deref() == Some("shell")
        && matches!(new_status, "idle" | "done")
        && fresh_body.is_empty()
    {
        println!("[alert] suppressed re-enter {new_status} for {pane} ({src})");
        // Outage must not wipe the baseline (cards.rs parity): an empty
        // screen reposts scrollback as fresh on the next tick.
        if should_anchor_baseline(&screen) {
            s.seen.lock().await.insert(pane.to_string(), screen);
        }
        return;
    }

    // A prompt job owns this pane — the watcher's live message / final
    // card covers it. (Seen is anchored by the job's finalize, so don't
    // consume here.) Reuses the snapshot above — same documented TOCTOU.
    if job_owned {
        return;
    }

    // Settle→settle bounce right after a prompt's final card carries no
    // fresh work — consume the baseline and stay quiet. Blocked is
    // excluded: input needed NOW always surfaces, never suppressed.
    let fresh_work = matches!(old.as_deref(), None | Some("working"));
    if !fresh_work
        && fresh_body.is_empty()
        && matches!(new_status, "idle" | "done")
        && let Some(t) = s.last_done.lock().await.get(pane)
        && t.elapsed() < Duration::from_secs(POST_PROMPT_QUIET_SECS)
    {
        println!("[alert] suppressed post-prompt {new_status} for {pane} ({src})");
        // Same outage guard as above: never anchor an empty screen.
        if should_anchor_baseline(&screen) {
            s.seen.lock().await.insert(pane.to_string(), screen);
        }
        return;
    }

    println!("[alert] {src}: {pane} {old:?}→{new_status}");

    // DM mode has no topics — legacy immediate pushes.
    if s.cfg.forum.is_none() {
        crate::notifier::dm::push_dm_alert(
            s,
            pane,
            &kind,
            raw_space,
            new_status,
            &screen,
            observed_at,
        )
        .await;
        return;
    }

    // Forum mode: blocked cards are handled up front (content-addressed,
    // so turned-over dialogs surface). done/idle arm the debounce: the
    // push waits to confirm the settle isn't mid-task flicker.
    let at = Instant::now();
    s.debounce
        .lock()
        .await
        .insert(pane.to_string(), (new_status.to_string(), at));
    println!("[alert] armed debounce {pane} → {new_status}");
    let s2 = s.clone();
    let pane2 = pane.to_string();
    let st2 = new_status.to_string();
    tokio::spawn(async move {
        crate::notifier::cards::settle_check(s2, pane2, st2, at).await;
    });
}

/// Agent identity for `pane`, served from the TTL cache when fresh.
///
/// Fail-open on a read error: a miss returns `None` (rendered as the
/// unknown kind) rather than caching a failure, so a herdr blip costs
/// one fetch instead of a minute of wrong identity.
pub(crate) async fn cached_agent(s: &AppState, pane: &str) -> Option<crate::types::AgentDetail> {
    {
        let mut c = s.agent_identity.lock().await;
        let now = std::time::Instant::now();
        // Prune on write: this is the one place a stale entry could
        // otherwise outlive its pane.
        c.retain(|_, (_, at)| {
            now.duration_since(*at).as_secs() < crate::state::AGENT_IDENTITY_TTL_SECS * 4
        });
        if let Some((d, at)) = c.get(pane)
            && now.duration_since(*at).as_secs() < crate::state::AGENT_IDENTITY_TTL_SECS
        {
            return Some(d.clone());
        }
    }
    let d = get_agent(&s.cfg.socket, pane).await.ok()?;
    s.agent_identity
        .lock()
        .await
        .insert(pane.to_string(), (d.clone(), std::time::Instant::now()));
    Some(d)
}
