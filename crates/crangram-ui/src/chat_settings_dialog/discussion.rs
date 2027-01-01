//! A member must see the history setting before confirming a link.
use std::sync::Arc;

use crangram_client::{
    ChatId, EditableChatKind,
    discussion_link::{
        DiscussionChange as Change, DiscussionPanel as Panel, DiscussionPeerSummary as Peer,
        DiscussionReview as Review, DiscussionSettingAction as Action,
    },
};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, Point, ScrollState, Text, TextWithOptions, composable,
        remember, rememberLazyListState,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::ChatSettingsViewModel,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, PillButtonEnabled, glass_modal_modifier, single_line_options},
};

#[composable]
pub(super) fn DiscussionEntry(
    chat: ChatId,
    kind: EditableChatKind,
    linked: Option<&Peer>,
    enabled: bool,
    vm: Handle<ChatSettingsViewModel>,
    palette: CrangramPalette,
) {
    let label = if kind == EditableChatKind::Channel {
        "Discussion group"
    } else {
        "Linked channel"
    };
    let title = linked.map(|p| p.title.clone());
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(5.0)),
        move || {
            Text(
                label,
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_secondary),
            );
            if let Some(name) = &title {
                TextWithOptions(
                    name.clone(),
                    Modifier::empty().test_tag("discussion-linked-title"),
                    text_style(15.0, FontWeight::MEDIUM, palette.text_primary),
                    single_line_options(),
                );
            }
            PillButtonEnabled(
                if title.is_some() {
                    "Unlink…"
                } else {
                    "Choose a group"
                }
                .into(),
                palette.accent_soft,
                palette.accent_text,
                enabled,
                Modifier::empty().test_tag("discussion-manage"),
                move || vm.get().on_discussion(chat, Action::Open),
            );
        },
    );
}

#[composable]
pub(super) fn DiscussionDialog(
    chat: ChatId,
    panel: Panel,
    vm: Handle<ChatSettingsViewModel>,
    palette: CrangramPalette,
) {
    if panel == Panel::Closed {
        return;
    }
    let cancel = Callback::new(move || vm.get().on_discussion(chat, Action::Cancel));
    crate::list_actions::ActionDialog(cancel.clone(), move |place| {
        let panel = panel.clone();
        let cancel = cancel.clone();
        Column(
            glass_modal_modifier(
                place.padding(12.0).width_in(0.0, 460.0).fill_max_width(),
                22.0,
                palette,
            )
            .keep_taps()
            .height_in(0.0, 520.0)
            .padding(16.0)
            .test_tag("discussion-settings-panel"),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
            move || {
                Text(
                    "Discussion",
                    Modifier::empty(),
                    text_style(19.0, FontWeight::BOLD, palette.text_primary),
                );
                let style = text_style(14.0, FontWeight::NORMAL, palette.text_secondary);
                match &panel {
                    Panel::Closed => return,
                    Panel::Loading => {
                        Text(
                            "Loading discussion groups…",
                            Modifier::empty().test_tag("discussion-loading"),
                            style,
                        );
                    }
                    Panel::Saving => {
                        Text(
                            "Saving discussion settings…",
                            Modifier::empty().test_tag("discussion-saving"),
                            style,
                        );
                    }
                    Panel::Failed(message) => {
                        Text(
                            message.clone(),
                            Modifier::empty().test_tag("discussion-error"),
                            style,
                        );
                        PillButton(
                            "Try again".into(),
                            palette.accent_soft,
                            palette.accent_text,
                            Modifier::empty().test_tag("discussion-retry"),
                            move || vm.get().on_discussion(chat, Action::Open),
                        );
                    }
                    Panel::Groups(groups) if groups.is_empty() => {
                        Text(
                            "No available groups. You need administrator rights to pin messages in an unlinked group.",
                            Modifier::empty().test_tag("discussion-groups-empty"),
                            style,
                        );
                    }
                    Panel::Groups(groups) => GroupChoices(chat, Arc::clone(groups), vm, palette),
                    Panel::Review(review) => ReviewChange(chat, review.clone(), vm, palette),
                }
                if panel != Panel::Saving {
                    let close = cancel.clone();
                    PillButton(
                        "Cancel".into(),
                        palette.surface,
                        palette.text_primary,
                        Modifier::empty().test_tag("discussion-cancel"),
                        move || close.call(),
                    );
                }
            },
        );
    });
}

#[composable]
fn GroupChoices(
    chat: ChatId,
    groups: Arc<[Peer]>,
    vm: Handle<ChatSettingsViewModel>,
    palette: CrangramPalette,
) {
    let scroll = rememberLazyListState();
    Text(
        "Choose a group for comments",
        Modifier::empty(),
        text_style(14.0, FontWeight::MEDIUM, palette.text_secondary),
    );
    LazyColumn(
        Modifier::empty()
            .weight_with_fill(1.0, false)
            .fill_max_width()
            .test_tag("discussion-groups"),
        scroll,
        LazyColumnSpec::new(),
        move |scope| {
            let keys = Arc::clone(&groups);
            let rows = Arc::clone(&groups);
            scope.items(
                LazyItems::new(rows.len()).key(move |i| keys[i].chat.stable_key() as u64),
                move |i| {
                    let group = &rows[i];
                    let id = group.chat;
                    let title = group.title.clone();
                    let subtitle = match id {
                        ChatId::Group(_) => "Basic group · upgrade required".to_owned(),
                        _ => group
                            .username
                            .as_ref()
                            .map_or_else(|| "Private group".to_owned(), |name| format!("@{name}")),
                    };
                    Column(
                        glass_modal_modifier(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_each(0.0, 0.0, 0.0, 6.0),
                            15.0,
                            palette,
                        )
                        .test_tag(format!("discussion-group-{}", id.stable_key()))
                        .clickable(move |_: Point| vm.get().on_discussion(chat, Action::Choose(id)))
                        .padding(12.0),
                        ColumnSpec::new(),
                        move || {
                            TextWithOptions(
                                title.clone(),
                                Modifier::empty(),
                                text_style(15.0, FontWeight::SEMI_BOLD, palette.text_primary),
                                single_line_options(),
                            );
                            TextWithOptions(
                                subtitle.clone(),
                                Modifier::empty(),
                                text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                                single_line_options(),
                            );
                        },
                    );
                },
            );
        },
    );
}

#[composable]
fn ReviewChange(
    chat: ChatId,
    review: Review,
    vm: Handle<ChatSettingsViewModel>,
    palette: CrangramPalette,
) {
    let (button, notice) = match review.change {
        Change::Upgrade => (
            "Upgrade group",
            "Telegram will permanently convert this basic group to a supergroup. You can review the link after the upgrade.",
        ),
        Change::Unlink => (
            "Unlink",
            "New channel posts will stop appearing in the group. Existing messages will stay in both chats.",
        ),
        Change::Link => (
            "Link group",
            "New channel posts will appear in this group. Channel readers can access the group and its message history.",
        ),
        Change::RevealHistoryAndLink => (
            "Show history and link",
            "This makes earlier messages visible to all new members, even if linking fails. Channel readers will have access to this group. New posts will appear here.",
        ),
    };
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let name = review.peer.title.clone();
    Column(
        Modifier::empty()
            .fill_max_width()
            .weight_with_fill(1.0, false)
            .vertical_scroll(scroll, false),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                name.clone(),
                Modifier::empty(),
                text_style(16.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            Text(
                notice,
                Modifier::empty().test_tag("discussion-change-notice"),
                text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
            );
        },
    );
    PillButton(
        button.into(),
        palette.accent,
        palette.text_on_accent,
        Modifier::empty().test_tag("discussion-confirm"),
        move || {
            vm.get()
                .on_discussion(chat, Action::Confirm(review.clone()));
        },
    );
}
