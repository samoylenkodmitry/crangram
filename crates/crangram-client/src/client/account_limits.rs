//! Compare the server's account quotas on request.
use crangram_tl::{
    TlDeserialize,
    api::{
        enums::{JsonValue, help::AppConfig},
        functions,
    },
};

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::{AccountLimits, AuthStage, DirtySlices};

fn publish(c: &mut TelegramClient, limits: AccountLimits) {
    c.self_extended_profile.account_limits = limits;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

// Account updates can arrive after the gift sheet closes. Reuse the loaded
// quotas and refresh the selected plan from the authoritative user record.
pub(super) fn plan_changed(c: &mut TelegramClient, user: &crate::updates::UserRecord) {
    c.mark_dirty_slices(DirtySlices::PROFILE.union(DirtySlices::EFFECTS_DICE_EMOJI));
    if let AccountLimits::Available { premium, .. } = &mut c.self_extended_profile.account_limits {
        *premium = Some(user.premium);
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(super) fn load(c: &mut TelegramClient) {
    if !matches!(c.auth_stage, AuthStage::Authorized)
        || c.self_extended_profile.account_limits == AccountLimits::Loading
    {
        return;
    }
    c.limits_seq = c.limits_seq.wrapping_add(1);
    let request = functions::help::GetAppConfig { hash: 0 };
    if c.link.is_ready()
        && tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &request,
            PendingRpc::AccountLimits(c.limits_seq),
        )
        .is_ok()
    {
        publish(c, AccountLimits::Loading);
    } else {
        publish(c, AccountLimits::Unavailable);
    }
}

pub(super) fn finish(c: &mut TelegramClient, seq: u64, body: Option<&[u8]>) {
    if c.limits_seq != seq || c.self_extended_profile.account_limits != AccountLimits::Loading {
        return;
    }
    let state = match body.and_then(|bytes| AppConfig::from_bytes(bytes).ok()) {
        Some(AppConfig::AppConfig(config)) => match config.config {
            JsonValue::JsonObject(object) => {
                let premium = c
                    .session
                    .user_id
                    .and_then(|uid| c.users.get(&uid))
                    .map(|user| user.premium);
                crate::account_limits::comparison(&object.value, premium)
            }
            _ => AccountLimits::Unavailable,
        },
        _ => AccountLimits::Unavailable,
    };
    publish(c, state);
}
