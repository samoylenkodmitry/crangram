//! Telegram requires an extra chain refresh only while joined.
//! https://core.telegram.org/api/end-to-end/group-calls#subchains
use std::time::Duration;

use coroflow::{FlowExt, MainScope, delay};
use crangram_client::ClientCommand;

use super::TelegramRepository;

const VERIFYING: Duration = Duration::from_secs(1);
const JOINED: Duration = Duration::from_secs(5);

pub(super) fn start(repo: TelegramRepository, scope: &MainScope) {
    let cadence = repo
        .group_call()
        .map(|state| {
            state.joined_conference().map(|chat| {
                let interval = if chat.verification.is_some() {
                    VERIFYING
                } else {
                    JOINED
                };
                (chat.call_ref, chat.visit, interval)
            })
        })
        .distinct_until_changed();
    scope.launch(async move {
        // Changing visits, leaving or completing verification cancels the old delay.
        cadence
            .collect_latest(move |current| async move {
                let Some((_, visit, interval)) = current else {
                    return;
                };
                loop {
                    delay(interval).await;
                    repo.dispatch(ClientCommand::RefreshConference(visit));
                }
            })
            .await;
    });
}
