# herdr-telegram

You're away from the desk when an agent stalls on a question. Telegram buzzes with the prompt and answer buttons — you tap one, the run continues. Start on desktop, finish on the phone.

- Classic mode uses one topic per pane: plain text is the prompt, titles sync 1:1 with Herdr.
- Prompts go straight to the agent (it orders concurrent input itself); `/cancel` aborts the turn.
- Blocked agents post answer cards: tap a button or type the answer.

## You need

- [Herdr](https://herdr.dev) running agents on this machine
- A bot token: [@BotFather](https://t.me/BotFather) → `/newbot`
- A forum supergroup: new group → enable Topics → bot as **admin**. One group per machine keeps hosts apart.

## Setup

```sh
cargo build --release
cp .env.example .env  # fill in below
./target/release/herdr-telegram
```

| Env | What |
| --- | --- |
| `TELEGRAM_BOT_TOKEN` | token from @BotFather |
| `TELEGRAM_CHAT_ID` | your numeric id ([@userinfobot](https://t.me/userinfobot); `TELEGRAM_CHAT_ID_*` adds co-owners) |
| `TELEGRAM_FORUM_CHAT_ID` | supergroup id, full negative form (omit for DM-only; alias `TELEGRAM_GROUP_CHAT_ID`) |
| `HERDR_SOCKET` | optional, default `~/.config/herdr/herdr.sock` |
| `HERDR_TELEGRAM_SKIP_WORKSPACES` | optional, comma-separated exact Herdr workspace labels. The bot skips their topics, cards, and alerts. |
| `FLEET_ROOT` | optional, Fleet repository root. Set together with the dashboard URL to enable report answers. |
| `FLEET_BIN` | optional, default `fleet`. Used for report lookup and voice delivery. |
| `FLEET_DASHBOARD_URL` | Fleet dashboard base URL, without the sign-in query. Set with `FLEET_ROOT` to enable report answers. |
| `FLEET_DASHBOARD_TOKEN_FILE` | optional, default `~/.local/state/omni-fleet/dashboard.token`. Read on each write. |
| `HERDR_STATE_DIR` | optional, state dir (default: launch directory — all runs must share one) |
| `HERDR_TG_PORT` | optional, guard port (default `47319`) |

Owners can tap an option on a mirrored Fleet report question or reply with up to 4,000 characters of text. The dashboard saves both as human answers.

In the primary owner DM (`TELEGRAM_CHAT_ID`), use `/liste` for pending decisions, `bana at` or `/dinle` for the oldest ones (default 5), and `/dinle ID` for a specific report. Declare projects and their workspace labels in Fleet. Skipped workspaces and projects with `telegram_mirror = false` are excluded.

Use the same Telegram bot and chat in Fleet. Configure Fleet speech and `fleet report speak ID --telegram`, leaving `[speech] telegram_commands = false` so only this bot polls.

## Compact forum

Set `HERDR_TELEGRAM_COMPACT=true` with a forum configured. Keep the same state directory across starts. The default is classic mode. Switching modes leaves the other mode's topics and mappings intact. Wait for active prompts to finish before switching.

- **Kontrol Merkezi** updates one message. Use `/agents` in the forum to find it. Browse workspaces and agents eight at a time. **Sohbet aç** opens a dedicated chat. After 15 minutes idle with no pending job, the bot closes the chat and keeps its history.
- **Karar Bekleyenler** receives blocked cards, errors and limit alerts. Answer using the card buttons. Use the typing button before a free-text answer.
- **Raporlar** receives silent batches of recent spontaneous completions (up to 30 per scan). Replies to explicit prompts stay in their conversation. The panel's Fleet list and audio buttons deliver privately to the primary owner.

Agent discovery and `/spawn` create no individual topics in compact mode. Explicit shell commands still open shell topics. Topic resets are disabled. Set the flag back to `false` to resume classic routing.

## Run

```sh
./target/release/herdr-telegram dev install  # write plist + bootstrap: auto-restart on crash/reboot, logs to bot.log
./target/release/herdr-telegram dev uninstall  # bootout + remove plist
launchctl bootout gui/$(id -u)/dev.herdr.telegram  # stop before manual runs — single instance only, else getUpdates Conflict (`dev install` to resume prod)
```

## Use

- `tgshape` (CLI, same binary) — stdin/file → phone-shaped stdout, exit non-zero on empty input or if shaping would empty a non-empty reply. Shares one implementation with the bot, so what you test is what gets posted. `--max-para N`, `--json`.
- `/shape [on|off]` — phone-shape final cards: long replies are split into short paragraphs, tables become bullets, blank-line pile-ups collapse. On by default; code blocks and lists pass through untouched.
- `/new` — a command index: lists only the commands that work on the surface you run it from (topic / General / DM), each with what it is for. Creates nothing.
- General: `/agents` `/spawn <kind> [space]` `/space [name]` `/shell [space]` `/pane [space]` `/start` `/reset` (all topics, `/reset <pane>` targets one) `/cancel` `/transient [on|off]` `/help` — topic/DM commands (`/quit` `/kill` `/split` `/read` `/output` `/status` `/keys` `/model` `/history` `/card` `/esc`) redirect here with guidance.
- Agent topic: plain text = prompt. `/new` `/agents` `/spawn <kind> [space]` `/read [n]` `/output [n]` `/model` `/quit` `/kill` `/keys` `/status` `/shell [space]` `/pane [space]` `/space [name]` `/split [right|down]` `/card` `/esc` `/cancel` `/transient [on|off]` `/reset` (this topic, bare only) `/history [n]` `/help` (+ `/start` shows help).
 - Shell topic: plain text = shell input; `/esc` sends a raw Esc. No agent here, so `/card`, `/model` and `/quit` refuse; `/shell` refuses too (already in a shell topic — use `/pane` for a second); everything else matches the agent list: `/cancel` (this pane) `/reset` (this topic, bare only) `/history [n]` `/keys` `/status` (shell card) `/read [n]` `/output [n]` `/kill` `/split [right|down]` `/pane [space]` `/space [name]` `/agents` `/spawn <kind> [space]` (see `/help`).
- `/space [name]` creates a space and opens its shell topic — works in any topic.
- `/spawn opencode` anywhere opens its topic (forum mode). DMs take the full set (reply picks the agent).
- No buttons and stuck? `/card` re-posts the card; `/esc` dismisses blocked dialogs.
- Topics carry a live kind icon (customs kept) and an identity card; titles sync either way, status never pins.

## Ops

`herdr-telegram dev` → console (rebuild on change, logs, topics, cleanup). One-shots: `dev status|logs|start|stop|restart|cleanup|build|install|uninstall`. Run prod on launchd; dev stays foreground.

## Security

Shell access over chat — treat it like SSH. Phone or bot token in hand means machine in hand. Owner-only by numeric id, nothing beyond that.

## Limitations

Hobby POC, not hardened: no audit log, plaintext local state, single instance. Needs network to Telegram. One bot, one Herdr socket, one machine.

## License

MIT
