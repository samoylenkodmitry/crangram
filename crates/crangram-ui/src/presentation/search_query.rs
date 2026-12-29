use std::time::Duration;

use coroflow::{Flow, FlowExt, MainScope};
use crangram_client::ClientCommand;

use crate::data::TelegramRepository;

const SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);

pub(crate) fn search_queries(input: impl Flow<Item = String>) -> impl Flow<Item = String> {
    scoped_queries(input.map(|text| (text, ()))).map(|(text, ())| text)
}

pub(super) fn scoped_queries<T: Clone + PartialEq + 'static>(
    input: impl Flow<Item = (String, T)>,
) -> impl Flow<Item = (String, T)> {
    input
        .map(|(text, scope)| (text.trim().to_owned(), scope))
        .distinct_until_changed()
        .transform_latest(async move |value: (String, T), emitter| {
            if !value.0.is_empty() {
                coroflow::delay(SEARCH_DEBOUNCE).await;
            }
            emitter.emit(value).await;
        })
        .skip_while(|(text, _)| text.is_empty())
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
