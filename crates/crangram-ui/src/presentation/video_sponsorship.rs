//! Playback time advances only while the fullscreen player is actually playing.
use std::{rc::Rc, sync::Arc, time::Duration};

use coroflow::{Clock, FlowExt, MainScope, MutableStateFlow, StateFlow};
use crangram_client::{
    ChatId, ClientCommand, SponsoredAction, SponsoredKey, SponsoredTarget, VideoSchedule,
    VideoWindow,
};

use super::app_messages::AppMessages;
use crate::data::TelegramRepository;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Session {
    chat: Option<ChatId>,
    elapsed: Duration,
    since: Option<Duration>,
}

impl Session {
    fn elapsed(self, now: Duration) -> Duration {
        self.elapsed
            .saturating_add(self.since.map_or(Duration::ZERO, |t| now.saturating_sub(t)))
    }
}

pub(crate) struct VideoSponsorship {
    clock: Arc<dyn Clock>,
    session: MutableStateFlow<Session>,
    visible: StateFlow<VideoWindow>,
    telegram: TelegramRepository,
    messages: Rc<AppMessages>,
}

impl VideoSponsorship {
    pub(crate) fn new(
        scope: &MainScope,
        telegram: TelegramRepository,
        messages: Rc<AppMessages>,
    ) -> Self {
        let clock = Arc::clone(scope.dispatcher().dispatcher().clock());
        let session = MutableStateFlow::new(Session::default());
        let current = MutableStateFlow::new(VideoWindow::default());
        let visible = current.as_state_flow();
        let time = Arc::clone(&clock);
        let plans = telegram
            .messages()
            .map(|m| m.sponsored_video)
            .distinct_until_changed();
        let changes = session
            .as_state_flow()
            .combine(plans, |s, p| (*s, p.clone()));
        scope.launch(async move {
            changes
                .collect_latest(async move |(active, plan)| {
                    let Some(plan) = plan.filter(|p| Some(p.chat) == active.chat) else {
                        current.set(VideoWindow::default());
                        return;
                    };
                    // Each wake is a server-defined boundary. A pause cancels the pending delay.
                    loop {
                        let window = plan.window(active.elapsed(time.now()));
                        let next = window.next;
                        current.set(window);
                        let Some(wait) = next.filter(|_| active.since.is_some()) else {
                            break;
                        };
                        coroflow::delay(wait).await;
                    }
                })
                .await;
        });
        Self {
            clock,
            session,
            visible,
            telegram,
            messages,
        }
    }

    pub(crate) fn visible(&self) -> StateFlow<VideoWindow> {
        self.visible.clone()
    }

    pub(crate) fn on_playback(&self, chat: ChatId, active_post: Option<i64>) {
        let playing = active_post.is_some();
        let current = self.session.value();
        if current.chat != Some(chat) {
            self.close();
            let Some(post) = active_post else { return };
            if !matches!(chat, ChatId::Channel(_))
                || self.telegram.active_chat().value() != Some(chat)
            {
                return;
            }
            self.session.set(Session {
                chat: Some(chat),
                since: Some(self.clock.now()),
                elapsed: Duration::ZERO,
            });
            self.telegram
                .dispatch(ClientCommand::SponsoredPlayback(Some((chat, post))));
        } else if playing != current.since.is_some() {
            let now = self.clock.now();
            self.session.set(Session {
                elapsed: current.elapsed(now),
                since: playing.then_some(now),
                ..current
            });
        }
    }

    pub(crate) fn close(&self) {
        if self.session.value().chat.is_some() {
            self.session.set(Session::default());
            self.telegram
                .dispatch(ClientCommand::SponsoredPlayback(None));
        }
    }

    fn plan(&self, key: &SponsoredKey) -> Option<Arc<VideoSchedule>> {
        if self.telegram.active_chat().value() != Some(key.chat)
            || self.session.value().chat != Some(key.chat)
        {
            return None;
        }
        self.telegram
            .messages()
            .value()
            .sponsored_video
            .filter(|p| p.chat == key.chat)
    }

    pub(crate) fn dismiss(&self, key: &SponsoredKey) {
        let Some(plan) = self.plan(key) else { return };
        let current = self.session.value();
        let now = self.clock.now();
        if let Some(elapsed) = plan.dismiss(current.elapsed(now), key) {
            self.session.set(Session {
                elapsed,
                since: current.since.map(|_| now),
                ..current
            });
        }
    }

    fn current(&self, key: &SponsoredKey) -> Option<Arc<crangram_client::SponsoredCard>> {
        let plan = self.plan(key)?;
        let window = plan.window(self.session.value().elapsed(self.clock.now()));
        window.card.filter(|c| c.key == *key)
    }

    pub(crate) fn link(&self, card: &crangram_client::SponsoredCard, url: &str) {
        if self.current(&card.key).as_deref() == Some(card) {
            self.messages
                .sponsor_link(&self.telegram, card, url, SponsoredTarget::Link);
        }
    }

    pub(crate) fn act(&self, key: &SponsoredKey, action: SponsoredAction) {
        if self.current(key).is_none()
            || (matches!(action, SponsoredAction::Viewed) && self.session.value().since.is_none())
        {
            return;
        }
        self.telegram
            .dispatch(ClientCommand::Sponsored(key.clone(), action));
    }
}
