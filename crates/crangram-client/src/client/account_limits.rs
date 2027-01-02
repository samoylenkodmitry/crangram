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

#[derive(Default)]
pub(super) struct FolderPlans {
    standard: crate::FolderLimits,
    premium: crate::FolderLimits,
}

fn select_folder_limits(c: &mut TelegramClient, user: Option<bool>) {
    let limits = match user {
        None => crate::FolderLimits::default(),
        Some(true) => c.folder_plans.premium,
        Some(false) => c.folder_plans.standard,
    };
    if c.folder_editor.limits != limits {
        c.folder_editor.limits = limits;
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

fn publish(c: &mut TelegramClient, limits: AccountLimits) {
    c.self_extended_profile.account_limits = limits;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

// Account updates can arrive after the gift sheet closes. Reuse the loaded
// quotas and refresh the selected plan from the authoritative user record.
pub(super) fn plan_changed(c: &mut TelegramClient, user: &crate::updates::UserRecord) {
    select_folder_limits(c, Some(user.premium));
    c.mark_dirty_slices(DirtySlices::PROFILE.union(DirtySlices::EFFECTS_DICE_EMOJI));
    if let AccountLimits::Available { premium, .. } = &mut c.self_extended_profile.account_limits {
        *premium = Some(user.premium);
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

// Remote purchases, renewals and account plan changes can complete in another app.
// Refresh only data the owner has already opened. Never repeat a payment or a change.
pub(super) fn resume(c: &mut TelegramClient) {
    if matches!(
        c.self_extended_profile.account_limits,
        AccountLimits::Available { .. }
    ) {
        load(c);
    }
    if matches!(
        c.self_extended_profile.stars_balance,
        crate::StarsBalance::Available(_)
    ) {
        super::stars_balance::load(c);
    }
    if !c
        .self_extended_profile
        .stars_subscriptions
        .entries
        .is_empty()
        && c.self_extended_profile
            .subscription_review
            .as_ref()
            .is_none_or(|review| review.phase == crate::SubscriptionPhase::Review)
    {
        super::stars_history::subscriptions(c, crate::StarsPage::Latest);
    }
    if !c.self_extended_profile.stars_history.entries.is_empty() {
        super::stars_history::load(c, crate::StarsPage::Latest);
    }
    if let Some((chat, collection)) = c.chat_info.as_ref().and_then(|info| {
        let gifts = info.extended.gifts.as_ref()?;
        gifts.page.as_ref().map(|_| (info.chat, gifts.collection))
    }) {
        super::profile_gifts::load(c, chat, collection, crate::StarsPage::Latest);
    }
    super::channel_revenue::resume(c);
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
        c.folder_plans = FolderPlans::default();
        select_folder_limits(c, None);
        publish(c, AccountLimits::Unavailable);
    }
}

pub(super) fn finish(c: &mut TelegramClient, seq: u64, body: Option<&[u8]>) {
    if c.limits_seq != seq || c.self_extended_profile.account_limits != AccountLimits::Loading {
        return;
    }
    let premium = c
        .session
        .user_id
        .and_then(|uid| c.users.get(&uid))
        .map(|user| user.premium);
    let mut plans = FolderPlans::default();
    let state = match body.and_then(|bytes| AppConfig::from_bytes(bytes).ok()) {
        Some(AppConfig::AppConfig(config)) => match config.config {
            JsonValue::JsonObject(object) => {
                super::group_call_stream::policy::apply(c, &object.value);
                plans.standard = crate::FolderLimits::parse(&object.value, "default");
                plans.premium = crate::FolderLimits::parse(&object.value, "premium");
                crate::account_limits::comparison(&object.value, premium)
            }
            _ => AccountLimits::Unavailable,
        },
        _ => AccountLimits::Unavailable,
    };
    c.folder_plans = plans;
    select_folder_limits(c, premium);
    publish(c, state);
}
