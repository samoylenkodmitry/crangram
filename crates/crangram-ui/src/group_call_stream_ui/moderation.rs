//! One moderation review for public video chats and the live story host.

use crangram_client::{
    ChatId, GroupCallCommentModeration as Moderation, GroupCallRef, LiveCommentRemoval,
    LiveCommentScope as Scope, LiveCommentSource as Source, LiveStoryTarget,
};
use cranpose::{
    prelude::{Modifier, Text, composable, rememberMutableStateOf},
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    list_actions::QuickMenu,
    presentation::{GroupCallViewModel, StoriesViewModel},
    switch_row::{SwitchLabel, SwitchRow},
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButtonEnabled},
};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Panel {
    Room(Handle<GroupCallViewModel>, GroupCallRef),
    Story(Handle<StoriesViewModel>, LiveStoryTarget),
}

impl Panel {
    pub(super) fn source(self) -> Source {
        match self {
            Self::Room(_, call) => Source::Room(call),
            Self::Story(_, story) => Source::Story(story),
        }
    }

    pub(super) fn tag(self) -> &'static str {
        match self {
            Self::Room(..) => "group-call-comment",
            Self::Story(..) => "live-story-comment",
        }
    }

    fn remove(self, id: i32, author: ChatId, scope: Scope, moderation: Moderation) {
        let review = LiveCommentRemoval {
            source: self.source(),
            message_id: id,
            author,
            scope,
            moderation,
        };
        match self {
            Self::Room(vm, _) => vm.get().on_moderate_comment(review),
            Self::Story(vm, _) => vm.get().on_moderate_comment(review),
        }
    }

    fn delete_own(self, id: i32, author: ChatId) {
        match self {
            Self::Room(vm, call) => vm.get().on_delete_comment(call, id, Moderation::DeleteOnly),
            Self::Story(..) => self.remove(id, author, Scope::Single, Moderation::DeleteOnly),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Access {
    Read,
    Own,
    Moderate,
}

#[composable]
pub(super) fn CommentActions(
    panel: Panel,
    access: Access,
    id: i32,
    author: ChatId,
    name: String,
    busy: bool,
    palette: CrangramPalette,
) {
    if access == Access::Read {
        return;
    }
    let review = rememberMutableStateOf(|| false);
    let label = if access == Access::Own {
        "Delete"
    } else {
        "Manage"
    };
    PillButtonEnabled(
        label.into(),
        palette.surface,
        palette.danger_red,
        !busy,
        Modifier::empty().test_tag(format!("{}-delete-{id}", panel.tag())),
        move || match access {
            Access::Own => panel.delete_own(id, author),
            Access::Moderate => review.set(true),
            Access::Read => {}
        },
    );
    if access != Access::Moderate || !review.get() {
        return;
    }
    let all = rememberMutableStateOf(|| false);
    let spam = rememberMutableStateOf(|| false);
    let dismiss = move || {
        review.set(false);
        all.set(false);
        spam.set(false);
    };
    QuickMenu(name, palette, Callback::new(dismiss), move || {
        let participant = all.get();
        let report = spam.get();
        Text(
            if participant {
                "Remove all comments by this author from this live stream?"
            } else {
                "Remove this comment from this live stream?"
            },
            Modifier::empty()
                .padding(8.0)
                .test_tag("live-comment-review"),
            text_style(13.0, FontWeight::NORMAL, palette.text_primary),
        );
        SwitchRow(
            SwitchLabel::new("All from this author", "live-comment-all"),
            participant,
            palette,
            move |next| all.set(next),
        );
        SwitchRow(
            SwitchLabel::new("Report spam", "live-comment-report"),
            report,
            palette,
            move |next| spam.set(next),
        );
        let confirm = match (participant, report) {
            (true, true) => "Delete all and report",
            (true, false) => "Delete all",
            (false, true) => "Delete and report",
            (false, false) => "Delete comment",
        };
        PillButtonEnabled(
            confirm.into(),
            palette.danger_red,
            palette.text_on_accent,
            !busy,
            Modifier::empty()
                .fill_max_width()
                .test_tag("live-comment-confirm"),
            move || {
                if !review.get_non_reactive()
                    || participant != all.get_non_reactive()
                    || report != spam.get_non_reactive()
                {
                    return;
                }
                dismiss();
                let scope = if participant {
                    Scope::Participant
                } else {
                    Scope::Single
                };
                let moderation = if report {
                    Moderation::DeleteAndReportSpam
                } else {
                    Moderation::DeleteOnly
                };
                panel.remove(id, author, scope, moderation);
            },
        );
        PillButtonEnabled(
            "Cancel".into(),
            palette.surface,
            palette.text_secondary,
            true,
            Modifier::empty()
                .fill_max_width()
                .test_tag("live-comment-cancel"),
            dismiss,
        );
    });
}
