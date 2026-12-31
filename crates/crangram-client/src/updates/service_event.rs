//! Details visible in service rows and chat previews.
use crangram_tl::api::types;

pub(super) fn topic(edit: &types::MessageActionTopicEdit) -> String {
    let mut changes = Vec::new();
    if let Some(title) = edit
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        changes.push(format!("Topic renamed to “{title}”"));
    }
    if let Some(icon) = edit.icon_emoji_id {
        changes.push(
            if icon == 0 {
                "Topic icon removed"
            } else {
                "Topic icon changed"
            }
            .into(),
        );
    }
    if let Some(closed) = edit.closed {
        changes.push(
            match (closed, changes.is_empty()) {
                (true, true) => "Topic closed",
                (false, true) => "Topic reopened",
                (true, false) => "Closed",
                (false, false) => "Reopened",
            }
            .into(),
        );
    }
    if let Some(hidden) = edit.hidden {
        changes.push(
            match (hidden, changes.is_empty()) {
                (true, true) => "Topic hidden",
                (false, true) => "Topic visible",
                (true, false) => "Hidden",
                (false, false) => "Visible",
            }
            .into(),
        );
    }
    if changes.is_empty() {
        "Topic updated".into()
    } else {
        changes.join(" · ")
    }
}

pub(super) fn conference(call: &types::MessageActionConferenceCall) -> String {
    let kind = if call.video {
        "group video call"
    } else {
        "group call"
    };
    let title = if call.video {
        "Group video call"
    } else {
        "Group call"
    };
    if call.missed {
        format!("Missed {kind}")
    } else if call.active {
        format!("{title} started")
    } else if let Some(seconds) = call.duration.filter(|value| *value > 0) {
        format!("{title} ended ({}:{:02})", seconds / 60, seconds % 60)
    } else {
        format!("{title} ended")
    }
}

pub(super) fn scheduled_call(timestamp: i32) -> String {
    if timestamp <= 0 {
        return "Voice chat scheduled".into();
    }
    let local = cranpose_services::utc_to_local_secs(i64::from(timestamp));
    let (year, month, day) = super::civil_from_days(local.div_euclid(86_400));
    let minutes = local.rem_euclid(86_400) / 60;
    format!(
        "Voice chat scheduled · {year:04}-{month:02}-{day:02} {:02}:{:02}",
        minutes / 60,
        minutes % 60
    )
}

pub(super) fn offer(event: &types::MessageActionStarGiftOnchainOffer) -> &'static str {
    if event.settled {
        "Gift sale completed"
    } else if event.cancelled {
        "Gift offer canceled"
    } else if event.declined {
        "Gift offer declined"
    } else if event.expired {
        "Gift offer expired"
    } else if event.cancelling {
        "Canceling gift offer"
    } else if event.accepted {
        "Gift offer accepted"
    } else {
        "On-chain gift offer"
    }
}
