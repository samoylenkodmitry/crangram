use std::time::Duration;

use coroflow::{Flow, FlowExt, MainScope};
use crangram_client::ClientCommand;

use crate::data::TelegramRepository;

const SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);

pub(crate) fn search_queries(input: impl Flow<Item = String>) -> impl Flow<Item = String> {
    input
        .map(|value| value.trim().to_owned())
        .distinct_until_changed()
        .transform_latest(async move |text: String, emitter| {
            if !text.is_empty() {
                coroflow::delay(SEARCH_DEBOUNCE).await;
            }
            emitter.emit(text).await;
        })
        .skip_while(String::is_empty)
        .distinct_until_changed()
}

pub(super) fn observe_search(
    scope: &MainScope,
    query: impl Flow<Item = String> + 'static,
    telegram: TelegramRepository,
    command: fn(String) -> ClientCommand,
) {
    scope.launch(async move {
        search_queries(query)
            .collect(move |value| telegram.dispatch(command(value)))
            .await;
    });
}
