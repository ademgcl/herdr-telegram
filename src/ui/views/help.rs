//! Help texts per surface (split from `views`: 500-line file limit).
//! Single source with routers — parity tests pin Help≡router.
use super::super::GENERAL_HINT;

pub fn help_text() -> &'static str {
    "`/new`     what works here: the commands for this surface\n\
     `/dinle [id]` or `bana at`  Fleet voice notes   `/liste`  pending decisions (primary DM)\n\
     `/shape [on|off]`  phone-shape replies (long text split, tables bulleted)\n\
     `/agents`   control panel: spaces, agents, ➕ spawn\n\
     `/spawn <kind> [space]`   spawn a new agent\n\
     `/space [name]`   new space + shell topic\n\
     `/model`    current model + free-Zen picker (opencode)\n\
     `/quit`     drop the agent to a shell (busy confirms)\n\
     `/kill`     close the pane completely (confirms first)\n\
     `/shell [space]`    open a fresh shell pane\n\
     `/pane [space]`     shell pane in this space, stays here\n\
     `/split`    sibling shell pane (longer side; or right|down)\n\
     `/read [n]`     recent output of focused agent (`/output [n]` too)\n\
     `/card`     re-post the question + buttons (never stuck)\n\
     `/esc`      guarded Esc: dismiss, blocked-only\n\
      `/status`   refresh agent status card\n\
      `/history [n]`  prompts you sent here (cross-device catch-up)\n\
      `/reset`    paced reset of all topics (re-sync from Herdr)\n\
      `/cancel [all|<pane>]` abort focused job(s), all = everything / exit keys-mode\n\
      `/transient [on|off]` keep or auto-remove the working message\n\
     `/keys <pane> y enter`   send raw keys\n\n\
     ↩️ reply to any bot message → talks to that agent\n\
     plain text → focused agent\n\n\
      alerts fire on ⛔ needs-input / ✅ finish — just reply to them"
}

/// General-topic help (extracted from the General router so parity
/// tests pin it like every other surface): topic/DM-scoped commands
/// redirect here with guidance instead of 404ing.
pub fn general_help_text() -> String {
    format!(
        "🤖 **Herdr Telegram Bot**\n\n\
     • `/new` — what works from General (and in a topic)\n     • `/shape [on|off]` — phone-shape replies\n     • `/agents` — open spaces & agents control panel\n\
     • `/spawn <kind> [space]` — spawn a new agent & topic\n\
      • `/shell [space]` — open a fresh shell pane & topic\n\
      • `/pane [space]` — shell pane in this space, stays here\n\
      • `/space [name]` — new space + shell topic\n\
     • `/model` — in an agent topic (or DM): model picker\n\
     • `/history [n]` — in an agent topic (or DM): recent prompts\n\
     • `/card` `/esc` — in an agent topic (or DM): fresh buttons / guarded dismiss\n\
     • `/quit` `/kill` `/split` `/read` `/output` `/status` `/keys` — inside the agent's topic (or DM)\n\
     • `/reset` — paced reset of all topics (re-sync from Herdr)\n\
      • `/cancel [all|<pane>]` — abort focused job(s), all = everything\n\
      • `/transient [on|off]` — keep or auto-remove the working message\n\n\
     {GENERAL_HINT}"
    )
}

pub fn topic_help_text(pane: &str, kind: &str) -> String {
    format!(
        "🤖 **{kind}** topic [{pane}]\n\n\
         • Plain text sends a prompt to this agent\n\
         • `/start` — show this help\n\
         • `/new` — what works in this topic\n         • `/shape [on|off]` — phone-shape replies\n         • `/agents` — spaces & agents panel (here)\n\
          • `/spawn <kind> [space]` — spawn a new agent & topic\n\
         • `/read [n]` or `/output [n]` — fetch recent terminal output\n\
         • `/history [n]` — recent prompts you sent here\n\
         • `/model` — current model + free-Zen picker (opencode)\n\
         • `/quit` — drop the agent to a shell (busy confirms)\n\
         • `/kill` — close this pane completely (confirms first)\n\
         • `/card` — re-post the question + buttons (never stuck)\n\
         • `/esc` — guarded Esc: dismiss, blocked-only\n\
          • `/shell [space]` — open a fresh shell pane\n\
          • `/pane [space]` — shell pane in this space, stays here\n\
          • `/space [name]` — new space + shell topic\n\
          • `/split` — sibling shell pane (longer side; or right|down)\n\
           • `/keys y enter` — send keystrokes\n\
          • `/cancel [all|<pane>]` — abort this pane (or scope), re-prompt to resume\n\
          • `/transient [on|off]` — keep or auto-remove the working message\n\
          • `/reset` — reset this topic (re-sync from Herdr)\n\
          • `/status` — refresh agent status card\n\
          • ✏️ rename this topic = renames in herdr (kept in sync)"
    )
}

/// Help for a shell-pane topic: the pane is a terminal now. Refuses
/// (`/quit`, `/card`, `/model`, `/shell`) are documented as behavior —
/// each has a router arm answering with guidance, never silence.
pub fn shell_help_text(pane: &str) -> String {
    format!(
        "💲 shell topic [{pane}]\n\n\
         • Plain text runs as a shell command\n\
         • `opencode`, `claude`, … — run one to re-enter as agent\n\
         • `/start` — show this help\n\
         • `/new` — what works in this topic\n         • `/shape [on|off]` — phone-shape replies\n         • `/agents` — spaces & agents panel (here)\n\
          • `/spawn <kind> [space]` — spawn a new agent & topic\n\
         • `/read [n]` — recent shell output (`/output [n]` too)\n\
         • `/history [n]` — recent shell commands\n\
         • `/esc` — send Esc (vim toggles mode)\n\
          • `/cancel [all|<pane>]` — abort this pane (or scope), re-prompt to resume\n\
          • `/transient [on|off]` — keep or auto-remove the working message\n\
          • `/space [name]` — new space + shell topic\n\
          • `/reset` — reset this topic (re-sync from Herdr)\n\
          • `/keys y enter` — send keystrokes\n\
          • `/kill` — close this pane completely (confirms first)\n\
         • `/pane [space]` — shell pane in this space, stays here\n\
         • `/split` — sibling shell pane (longer side; or right|down)\n\
         • `/status` — shell card\n\
         • `/quit` — already a shell (nothing to drop)\n\
         • `/card` — nothing to answer in a shell\n\
         • `/model` — no agent here (run one first)\n\
         • `/shell` — already in a shell topic (`/pane` for a second)\n\
         • ✏️ rename this topic = renames in herdr (kept in sync)"
    )
}

/// One-liner for `/shape` (text lives with the other status lines so
/// help and the reply cannot drift).
pub fn shape_status(on: bool) -> String {
    if on {
        "📱 phone shaping is ON — long replies are broken into short paragraphs, tables become bullets".to_string()
    } else {
        "📱 phone shaping is OFF — replies are sent exactly as written".to_string()
    }
}

/// Which surface `/new` was run from. The index only lists what works
/// there, so nobody reads 26 lines to find the two that apply.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    /// Inside a bound topic — the space/tab/split are already known.
    Topic,
    /// General: no binding, so only the creating commands apply.
    General,
    /// DM: one agent, so the agent-scoped commands apply.
    Dm,
}

/// `/new` — a command index, deliberately not a creator.
///
/// It exists because the surface is the thing people get wrong: the same
/// command works in a topic and 404s in General, and the binding (which
/// space, which tab, which pane) is invisible in a chat. So each line
/// says where it runs and what it is for, and nothing else.
pub fn new_index(scope: Scope) -> String {
    let head = match scope {
        Scope::Topic => "🧭 **this topic** — space, tab and pane are already bound\n",
        Scope::General => {
            "🧭 **General** — no space or pane yet, so these are the ones that work here\n"
        }
        Scope::Dm => "🧭 **this chat** — one agent, so its commands apply\n",
    };
    let body = match scope {
        Scope::Topic => concat!(
            "`/read [n]`  recent output      `/status`   refresh status\n",
            "`/card`  re-post the buttons   `/esc`      dismiss if blocked\n",
            "`/model`  model picker         `/quit`     back to a shell\n",
            "`/keys y enter`  send keys      `/cancel`   abort this pane\n",
            "`/split`  sibling shell pane    `/shell`    new shell pane\n",
            "`/kill`  close this pane       `/reset`    re-sync this topic\n",
            "\nrename this topic = renames in herdr too.",
        ),
        Scope::General => concat!(
            "`/spawn <kind> [space]`  new agent + topic   `/shell [space]`  new shell + topic\n",
            "`/pane [space]`  shell pane in a space        `/space [name]`  new space + topic\n",
            "`/agents`  spaces & agents panel\n",
            "`/read` `/status` `/model` `/history`  need a topic or DM — open one first.",
        ),
        Scope::Dm => concat!(
            "`/liste`  Fleet decisions   `/dinle [id]`  request audio (primary DM)\n",
            "`/read [n]`  recent output      `/status`   refresh status\n",
            "`/card`  re-post the buttons   `/esc`      dismiss if blocked\n",
            "`/model`  model picker         `/quit`     back to a shell\n",
            "`/keys y enter`  send keys      `/cancel`   abort this job\n",
            "`/spawn <kind> [space]`  another agent + topic",
        ),
    };
    format!("{head}\n{body}\n\n`/new` again anywhere for this list.")
}
