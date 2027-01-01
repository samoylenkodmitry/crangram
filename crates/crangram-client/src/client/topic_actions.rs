//! Actions on one topic in a forum. Only Telegram's acknowledgement changes the list.
use crangram_tl::{
    TlDeserialize,
    api::{functions, types},
};

use super::{PendingRpc, TelegramClient, expressions, mutes, ringtone_files, tracked_rpc};
use crate::{
    AuthStage, ChatId, DirtySlices, NotificationLink, NotifyMutePreset, NotifySound, TopicSound,
    model::TopicAction, notify_settings::TopicAlerts,
};

#[derive(Clone, Copy)]
enum Change {
    ReadThrough(i32),
    MuteUntil(i32),
    LoadForMute(NotificationLink, NotifyMutePreset),
    NotificationMute(NotificationLink, i32),
    Previews(Option<bool>),
    Sound(TopicSound),
    Reset,
}

impl Change {
    fn preferences(self, c: &TelegramClient, chat: ChatId, id: i32) -> Option<TopicAlerts> {
        if matches!(self, Self::Reset) {
            return Some(TopicAlerts::default());
        }
        if !matches!(self, Self::Previews(_) | Self::Sound(_)) {
            return None;
        }
        let mut next = c
            .notify_settings
            .topic_alerts
            .get(&(chat, id))
            .cloned()
            .unwrap_or_default();
        match self {
            Self::Previews(value) => next.show_previews = value,
            Self::Sound(choice) => {
                next.sound = match choice {
                    TopicSound::Silent => Some(NotifySound::None),
                    TopicSound::System => Some(NotifySound::Default),
                    TopicSound::Ringtone(id) => Some(NotifySound::Ringtone(id)),
                    TopicSound::Inherit => None,
                }
            }
            _ => return None,
        }
        Some(next)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Request {
    chat: ChatId,
    topic_id: i32,
    change: Change,
}

pub(super) fn perform(c: &mut TelegramClient, chat: ChatId, topic_id: i32, action: TopicAction) {
    let Some(row) = c
        .forum_topics
        .get(&chat.stable_key())
        .and_then(|list| list.rows().iter().find(|r| r.id == topic_id))
    else {
        return;
    };
    if c.active_chat != Some(chat) {
        return;
    }
    let change = match action {
        TopicAction::MarkRead if row.unread_count > 0 && row.top_message > row.read_max_id => {
            Change::ReadThrough(row.top_message)
        }
        TopicAction::MarkRead => return,
        TopicAction::Mute => Change::MuteUntil(i32::MAX),
        TopicAction::Unmute => Change::MuteUntil(0),
        TopicAction::Snooze(duration) => {
            let now = cranpose_services::unix_time_secs() as i32;
            let Some(until) = duration.checked_until(now) else {
                failed(c);
                return;
            };
            Change::MuteUntil(until)
        }
        TopicAction::Previews(value) => Change::Previews(value),
        TopicAction::Sound(TopicSound::Ringtone(id))
            if !c.notify_settings.ringtones.iter().any(|tone| tone.id == id) =>
        {
            failed(c);
            return;
        }
        TopicAction::Sound(sound) => Change::Sound(sound),
        TopicAction::UseGroupSettings
            if c.mutes.has_override(chat, topic_id)
                || c.notify_settings
                    .topic_alerts
                    .contains_key(&(chat, topic_id)) =>
        {
            Change::Reset
        }
        TopicAction::UseGroupSettings => return,
    };
    submit(c, chat, topic_id, change);
}

// A system notification can outlive the visible topic list.
pub(super) fn mute_from_notification(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: i32,
    link: NotificationLink,
    preset: NotifyMutePreset,
) -> bool {
    // A cold start has no reliable topic preferences. Read the full record
    // before replacing it so mute cannot reset hidden previews or a tone.
    submit(c, chat, topic_id, Change::LoadForMute(link, preset))
}

fn submit(c: &mut TelegramClient, chat: ChatId, topic_id: i32, change: Change) -> bool {
    let read = matches!(change, Change::ReadThrough(_));
    if (!read && c.notify_settings.resetting)
        || c.pending_rpcs.values().any(|rpc| {
            matches!(rpc, PendingRpc::TopicAction(r) if r.chat == chat && r.topic_id == topic_id
            && matches!(r.change, Change::ReadThrough(_)) == read)
        })
    {
        return false;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return false;
    };
    let pending = PendingRpc::TopicAction(Request {
        chat,
        topic_id,
        change,
    });
    let result = match change {
        Change::LoadForMute(..) => tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &functions::account::GetNotifySettings {
                peer: mutes::topic_peer(peer, topic_id),
            },
            pending,
        ),
        Change::ReadThrough(read_max_id) => tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &functions::messages::ReadDiscussion {
                peer,
                msg_id: topic_id,
                read_max_id,
            },
            pending,
        ),
        _ => {
            let until = match change {
                Change::MuteUntil(value) | Change::NotificationMute(_, value) => Some(value),
                Change::Reset => None,
                _ => c.mutes.topic_deadline(chat, topic_id),
            };
            let alerts = change.preferences(c, chat, topic_id);
            let req = mutes::topic_request(c, chat, topic_id, peer, until, alerts.as_ref());
            tracked_rpc(&mut c.link, &mut c.pending_rpcs, &req, pending)
        }
    };
    if result.is_err() {
        failed(c);
        return false;
    }
    true
}

impl Request {
    pub(super) fn changes_alerts(&self, topic: Option<(ChatId, i32)>) -> bool {
        !matches!(self.change, Change::ReadThrough(_))
            && topic.is_none_or(|key| key == (self.chat, self.topic_id))
    }

    pub(super) fn confirmed_mute(self, deadline: Option<i32>) -> Option<NotificationLink> {
        match self.change {
            Change::NotificationMute(link, until) if Some(until) == deadline => Some(link),
            _ => None,
        }
    }

    fn mute_after_load(
        self,
        c: &mut TelegramClient,
        body: &[u8],
        link: NotificationLink,
        preset: NotifyMutePreset,
    ) {
        if !matches!(c.auth_stage, AuthStage::Authorized)
            || c.session.account_key() != Some(link.account_key())
            || c.app_lock.hides_alerts()
            || !c.app_lock.admits_content()
            || c.notify_settings.resetting
        {
            return;
        }
        let Ok(settings) = types::PeerNotifySettings::from_bytes(body) else {
            failed(c);
            return;
        };
        mutes::observe_topic(c, self.chat, self.topic_id, &settings);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        let Some(until) = preset.checked_until(cranpose_services::unix_time_secs() as i32) else {
            failed(c);
            return;
        };
        if !submit(
            c,
            self.chat,
            self.topic_id,
            Change::NotificationMute(link, until),
        ) {
            failed(c);
        }
    }

    pub(super) fn on_result(self, c: &mut TelegramClient, body: &[u8]) {
        if let Change::LoadForMute(link, preset) = self.change {
            self.mute_after_load(c, body, link, preset);
            return;
        }
        if !matches!(bool::from_bytes(body), Ok(true)) {
            failed(c);
            return;
        }
        match self.change {
            Change::ReadThrough(max_id) => {
                expressions::apply_topic_read(c, self.chat, self.topic_id, max_id);
            }
            _ => {
                match self.change {
                    Change::MuteUntil(until) | Change::NotificationMute(_, until) => {
                        c.mutes.set(self.chat, Some(self.topic_id), Some(until));
                        if let Some(link) = self.confirmed_mute(Some(until)) {
                            c.posted_alerts.dismiss(link);
                        }
                    }
                    Change::Reset => c.mutes.set(self.chat, Some(self.topic_id), None),
                    _ => {}
                }
                if let Some(alerts) = self.change.preferences(c, self.chat, self.topic_id) {
                    if let Some(sound) = &alerts.sound {
                        ringtone_files::selected(c, sound);
                    }
                    mutes::record_alerts(c, self.chat, self.topic_id, alerts);
                }
                c.mark_dirty_slices(DirtySlices::MESSAGES);
            }
        }
    }
}

pub(super) fn failed(c: &mut TelegramClient) {
    c.status_banner = Some("Could not update this topic. Try again.".into());
    c.mark_dirty();
}
