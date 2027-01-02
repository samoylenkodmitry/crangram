// Store-scoped ViewModel for Telegram Stories tray, viewer, replies/reactions/reporting,
// publishing, editing, archive, highlights, and paginated viewer lists (B04 + B05).

use std::sync::Arc;

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    ChannelFeedTab, ChatId, ClientCommand, LiveStoryEndAction, StartLiveStoryRequest, StoriesState,
    StoryCollectionKind, StoryDraft, StoryEditDraft, StoryMuteAction, StoryPinAction,
    StoryStepDirection, StoryViewersPage,
};

use crate::data::TelegramRepository;

pub(crate) struct StoriesViewModel {
    telegram: TelegramRepository,
}

impl StoriesViewModel {
    pub(crate) fn new(_scope: MainScope, telegram: TelegramRepository) -> Self {
        Self { telegram }
    }

    pub(crate) fn state(&self) -> StateFlow<Arc<StoriesState>> {
        self.telegram.stories()
    }

    pub(crate) fn connection(&self) -> StateFlow<crangram_client::ConnectionStatus> {
        self.telegram.connection()
    }

    pub(crate) fn on_open_tray(&self) {
        let state = self.state().value();
        if state.tray_state_token.is_none() && state.tray_error.is_none() {
            self.on_refresh_tray();
        }
    }

    pub(crate) fn on_retry_tray(&self) {
        let state = self.state().value();
        if state.tray_error.is_some() {
            if state.has_more_tray && state.tray_state_token.is_some() {
                self.on_next_tray_page();
            } else {
                self.on_refresh_tray();
            }
        }
    }

    fn on_refresh_tray(&self) {
        if self.connection().value().can_submit_message() && !self.state().value().tray_loading {
            self.telegram.dispatch(ClientCommand::LoadStoriesTray {
                hidden: false,
                next_page: false,
            });
        }
    }

    pub(crate) fn on_next_tray_page(&self) {
        let state = self.state().value();
        if self.connection().value().can_submit_message()
            && !state.tray_loading
            && state.has_more_tray
            && state.tray_state_token.is_some()
        {
            self.telegram.dispatch(ClientCommand::LoadStoriesTray {
                hidden: false,
                next_page: true,
            });
        }
    }

    pub(crate) fn reactions(&self) -> StateFlow<crate::data::ReactionsSlice> {
        self.telegram.reactions()
    }

    pub(crate) fn reaction_choices(
        reactions: &crate::data::ReactionsSlice,
        current: Option<&str>,
    ) -> Arc<[String]> {
        let catalog = &reactions.catalog;
        let available: std::collections::HashSet<_> = catalog
            .available
            .iter()
            .filter(|item| reactions.premium || item.available_free)
            .filter_map(|item| item.reaction.as_emoji())
            .collect();
        let mut seen = std::collections::HashSet::new();
        // The current choice must remain removable even if eligibility changed.
        current
            .into_iter()
            .chain(
                std::iter::once(&catalog.default_reaction)
                    .chain(catalog.recent.iter().map(|item| &item.reaction))
                    .chain(catalog.available.iter().map(|item| &item.reaction))
                    .filter_map(|reaction| reaction.as_emoji())
                    .filter(|emoji| available.contains(emoji)),
            )
            .filter(|emoji| !emoji.is_empty() && seen.insert(*emoji))
            .map(str::to_owned)
            .collect()
    }

    pub(crate) fn on_open_viewer(&self, peer: ChatId, story_id: Option<i32>) {
        self.telegram
            .dispatch(ClientCommand::OpenStoryViewer { peer, story_id });
    }

    pub(crate) fn on_step(&self, direction: StoryStepDirection) {
        self.telegram
            .dispatch(ClientCommand::StepStoryViewer { direction });
    }

    pub(crate) fn on_open_broadcast(&self, story: crangram_client::StoryBroadcast) {
        self.telegram
            .dispatch(ClientCommand::OpenStoryBroadcast(story));
    }

    pub(crate) fn on_close_viewer(&self) {
        self.telegram.dispatch(ClientCommand::CloseStoryViewer);
    }

    pub(crate) fn on_react(&self, peer: ChatId, story_id: i32, emoji: Option<String>) {
        self.telegram.dispatch(ClientCommand::ReactToStory {
            peer,
            story_id,
            emoji,
        });
    }

    pub(crate) fn on_reply(&self, peer: ChatId, story_id: i32, text: String) {
        self.telegram.dispatch(ClientCommand::ReplyToStory {
            peer,
            story_id,
            text,
        });
    }

    pub(crate) fn on_set_muted(&self, peer: ChatId, action: StoryMuteAction) {
        self.telegram
            .dispatch(ClientCommand::SetPeerStoriesMuted { peer, action });
    }

    pub(crate) fn on_report(&self, peer: ChatId, story_id: i32, message: String) {
        self.telegram.dispatch(ClientCommand::ReportStory {
            peer,
            story_id,
            message,
        });
    }

    pub(crate) fn on_open_composer(&self) {
        self.telegram.dispatch(ClientCommand::OpenStoryComposer);
    }

    pub(crate) fn on_close_composer(&self) {
        self.telegram.dispatch(ClientCommand::CloseStoryComposer);
    }

    pub(crate) fn on_publish(&self, draft: StoryDraft) {
        self.telegram
            .dispatch(ClientCommand::PublishStory(Box::new(draft)));
    }

    pub(crate) fn on_publish_channel(&self, channel: ChatId, draft: StoryDraft) {
        self.telegram.dispatch(ClientCommand::PublishChannelStory {
            channel,
            draft: Box::new(draft),
        });
    }

    pub(crate) fn on_edit(&self, draft: StoryEditDraft) {
        self.telegram
            .dispatch(ClientCommand::EditStory(Box::new(draft)));
    }

    pub(crate) fn on_delete(&self, peer: ChatId, story_id: i32) {
        self.telegram
            .dispatch(ClientCommand::DeleteStory { peer, story_id });
    }

    pub(crate) fn on_toggle_highlight(&self, peer: ChatId, story_id: i32, action: StoryPinAction) {
        self.telegram.dispatch(ClientCommand::ToggleStoryHighlight {
            peer,
            story_id,
            action,
        });
    }

    pub(crate) fn on_open_collection(&self, kind: StoryCollectionKind) {
        self.telegram
            .dispatch(ClientCommand::OpenStoryCollection { kind });
    }

    pub(crate) fn on_close_collection(&self) {
        self.telegram.dispatch(ClientCommand::CloseStoryCollection);
    }

    pub(crate) fn on_load_viewers(&self, peer: ChatId, story_id: i32, page: StoryViewersPage) {
        self.telegram.dispatch(ClientCommand::LoadStoryViewers {
            peer,
            story_id,
            page,
        });
    }

    pub(crate) fn on_open_repost_story(&self, peer: ChatId, story_id: i32) {
        self.telegram
            .dispatch(ClientCommand::OpenRepostStory { peer, story_id });
    }

    pub(crate) fn on_open_live_story(&self) {
        self.telegram.dispatch(ClientCommand::OpenLiveStory);
    }

    pub(crate) fn on_close_live_story(&self) {
        self.telegram.dispatch(ClientCommand::CloseLiveStory);
    }

    pub(crate) fn on_start_live_story(&self, request: StartLiveStoryRequest) {
        self.telegram
            .dispatch(ClientCommand::StartLiveStory(request));
    }

    pub(crate) fn on_moderate_comment(&self, review: crangram_client::LiveCommentRemoval) {
        self.telegram
            .dispatch(ClientCommand::ModerateLiveComment(review));
    }

    pub(crate) fn on_load_authors(&self, target: crangram_client::LiveStoryTarget) {
        self.telegram
            .dispatch(ClientCommand::LoadLiveStoryAuthors(target));
    }

    pub(crate) fn on_select_author(
        &self,
        target: crangram_client::LiveStoryTarget,
        author: ChatId,
    ) {
        self.telegram
            .dispatch(ClientCommand::SetLiveStoryAuthor { target, author });
    }

    pub(crate) fn on_send_live_story_comment(
        &self,
        target: crangram_client::LiveStoryTarget,
        author: ChatId,
        text: String,
    ) {
        self.telegram.dispatch(ClientCommand::SendLiveStoryComment {
            target,
            author,
            text,
        });
    }

    pub(crate) fn on_end_live_story(
        &self,
        target: crangram_client::LiveStoryTarget,
        action: LiveStoryEndAction,
    ) {
        self.telegram
            .dispatch(ClientCommand::EndLiveStory { target, action });
    }

    pub(crate) fn on_open_channel_feed(&self) {
        self.telegram
            .dispatch(ClientCommand::OpenChannelFeed(ChannelFeedTab::Subscribed));
    }
}
