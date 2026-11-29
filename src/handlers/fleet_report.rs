//! Telegram replies to Fleet's mirrored report questions.
use crate::{
    fleet::{Fleet, QUESTION_SEPARATOR, question_id},
    state::AppState,
    types::Res,
};
use serde_json::{Value, json};
use std::time::Duration;

pub(super) const CALLBACK_PREFIX: &str = "fr:";

pub(super) async fn handle_option(s: &AppState, cb: &Value, data: &str) {
    let Some(id) = cb["id"].as_str() else { return };
    let (Some(chat), Some(mid), Some(question)) = (
        cb["message"]["chat"]["id"].as_i64(),
        cb["message"]["message_id"].as_i64(),
        cb["message"]["text"].as_str(),
    ) else {
        s.tg.answer_callback(id, Some("Fleet question is unavailable."))
            .await;
        return;
    };
    let Some(fleet) = &s.cfg.fleet else {
        s.tg.answer_callback(id, Some("Fleet is not configured."))
            .await;
        return;
    };
    if !s
        .topic_visible(chat, cb["message"]["message_thread_id"].as_i64())
        .await
    {
        s.tg.answer_callback(id, Some("This topic is unavailable."))
            .await;
        return;
    }

    let keyboard = cb["message"]["reply_markup"]["inline_keyboard"].as_array();
    if keyboard.is_some() {
        // The original keyboard can be restored if lookup or save fails.
        let _ = tokio::time::timeout(Duration::from_secs(1), s.tg.strip_buttons(chat, mid)).await;
    }
    match save_option(
        fleet,
        s.tg.http(),
        data,
        question,
        keyboard.map(Vec::as_slice),
    )
    .await
    {
        Ok(option) => {
            s.tg.answer_callback(id, Some("Fleet answer saved.")).await;
            s.tg.edit_msg(
                chat,
                mid,
                &format!("{question}\n\n✓ {option}"),
                Some(json!([])),
            )
            .await;
        }
        Err(_) => {
            s.tg.answer_callback(id, Some("Couldn't save Fleet answer."))
                .await;
            if let Some(keyboard) = keyboard {
                s.tg.set_inline_keyboard(chat, mid, json!(keyboard)).await;
            }
        }
    }
}

fn option_indices(data: &str) -> Option<(u64, usize, usize)> {
    let (number, rest) = data.strip_prefix(CALLBACK_PREFIX)?.split_once(':')?;
    let (question, option) = rest.split_once(':')?;
    Some((
        number.parse().ok()?,
        question.parse().ok()?,
        option.parse().ok()?,
    ))
}

async fn save_option(
    fleet: &Fleet,
    http: &reqwest::Client,
    data: &str,
    question_message: &str,
    keyboard: Option<&[Value]>,
) -> Res<String> {
    let (number, q, i) = option_indices(data).ok_or("invalid Fleet callback")?;
    let id = question_id(question_message).ok_or("missing Fleet question")?;
    if fleet.report_id(number).await? != id {
        return Err("Fleet callback report mismatch".into());
    }
    let report = fleet.load_report(id).await?;
    let ask = report.asks.get(q).ok_or("unknown Fleet question")?;
    if question_message != format!("{id}{QUESTION_SEPARATOR}{}", ask.text) {
        return Err("Fleet callback question changed".into());
    }
    let option = ask.options.get(i).ok_or("unknown Fleet option")?;
    if let Some(keyboard) = keyboard
        && !keyboard
            .iter()
            .filter_map(Value::as_array)
            .flatten()
            .any(|button| {
                button["callback_data"].as_str() == Some(data)
                    && button["text"].as_str() == Some(option)
            })
    {
        return Err("Fleet callback option changed".into());
    }
    // An older coordinator answer does not satisfy an owner's tap.
    // An already-saved human answer covers update replay.
    if !report.has_human_answer(ask, option) {
        fleet.answer(http, id, &ask.id, option).await?;
    }
    Ok(option.clone())
}

pub(crate) async fn handle_reply(s: &AppState, chat: i64, msg: &Value) -> bool {
    let (Some(fleet), Some(question), Some(text)) = (
        &s.cfg.fleet,
        msg["reply_to_message"]["text"].as_str(),
        msg["text"].as_str(),
    ) else {
        return false;
    };
    if msg["reply_to_message"]["from"]["is_bot"].as_bool() == Some(false) {
        return false;
    }
    let Some(id) = question_id(question) else {
        return false;
    };
    let thread = msg["message_thread_id"]
        .as_i64()
        .filter(|&thread| thread != 1);
    let ack = if text.trim().is_empty() || text.chars().count() > 4000 {
        "Fleet replies must be 1–4000 characters."
    } else if fleet.reply(s.tg.http(), id, text).await.is_ok() {
        "✓ Fleet reply saved."
    } else {
        "Couldn't save Fleet reply."
    };
    s.tg.send_msg(chat, thread, ack, None).await;
    true
}
