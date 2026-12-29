//! Read and change the account timer only in response to an explicit settings action.
use crangram_tl::{
    TlDeserialize,
    api::{
        functions::account::{GetAccountTtl, SetAccountTtl},
        types::AccountDaysTtl,
    },
};

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::{AccountInactivity as State, DirtySlices, InactivityDays};

#[derive(Clone, Copy)]
pub(crate) enum Request {
    Read,
    Write {
        current: InactivityDays,
        requested: InactivityDays,
    },
}

impl Request {
    pub(super) fn send(self, c: &mut TelegramClient) {
        if matches!(c.inactivity, State::Loading | State::Saving) {
            return;
        }
        let pending = PendingRpc::Inactivity(self);
        let (sent, next) = match self {
            Self::Read => (
                tracked_rpc(&mut c.link, &mut c.pending_rpcs, &GetAccountTtl, pending),
                State::Loading,
            ),
            Self::Write { current, requested } => {
                if requested == current || c.inactivity.period() != Some(current) {
                    return;
                }
                let rpc = SetAccountTtl {
                    ttl: AccountDaysTtl {
                        days: requested.days(),
                    },
                };
                (
                    tracked_rpc(&mut c.link, &mut c.pending_rpcs, &rpc, pending),
                    State::Saving,
                )
            }
        };
        publish(
            c,
            if sent.is_ok() {
                next
            } else {
                State::Unavailable
            },
        );
    }

    pub(super) fn receive(self, c: &mut TelegramClient, body: &[u8]) {
        let result = match self {
            Self::Read => AccountDaysTtl::from_bytes(body)
                .ok()
                .and_then(|ttl| InactivityDays::new(ttl.days))
                .map_or(State::Unavailable, State::Current),
            Self::Write { requested, .. } if matches!(bool::from_bytes(body), Ok(true)) => {
                State::Updated(requested)
            }
            Self::Write { .. } => State::Unconfirmed,
        };
        publish(c, result);
    }

    pub(super) fn fail(self, c: &mut TelegramClient, error: &str) {
        let state = match self {
            Self::Write { current, .. } if error == "TTL_DAYS_INVALID" => {
                State::InvalidPeriod(current)
            }
            _ => State::Unavailable,
        };
        publish(c, state);
    }
}

fn publish(c: &mut TelegramClient, state: State) {
    c.inactivity = state;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn disconnected(c: &mut TelegramClient) {
    match c.inactivity {
        State::Saving => publish(c, State::Unconfirmed),
        State::Loading => publish(c, State::Unavailable),
        _ => {}
    }
}
