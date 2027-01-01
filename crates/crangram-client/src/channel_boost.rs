//! Review one boost from the signed-in account before assigning it to an open profile.

use crate::ChatId;

/// One active boost returned by Telegram.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct BoostSlot {
    /// Slot number used in premium.applyBoost.
    pub slot: i32,
    /// The current recipient, if any.
    pub assigned: Option<ChatId>,
    /// Current recipient name when supplied by Telegram.
    pub name: Option<String>,
    /// Unix time of expiry.
    pub expires: i32,
    /// Earliest Unix time for reassignment.
    pub cooldown_until: Option<i32>,
}

impl BoostSlot {
    /// The account may use a free slot or explicitly transfer a named slot.
    pub fn can_assign(&self, target: ChatId, now: i64) -> bool {
        self.assigned != Some(target)
            && (self.assigned.is_none() || self.name.is_some())
            && i64::from(self.expires) > now
            && self.cooldown_until.is_none_or(|at| i64::from(at) <= now)
    }
}

/// Current step in the profile boost dialog.
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum BoostStep {
    /// Channel administration for existing prepaid prizes.
    Giveaway(crate::GiveawayStep),
    /// Fetch available and assigned slots.
    Loading,
    /// Pick a slot, including eligible transfers.
    Choose(Vec<BoostSlot>),
    /// Confirm the exact assignment and expiration.
    Review(BoostSlot),
    /// Recheck the selected slot and request the change once.
    Applying,
    /// Telegram returned the new recipient for this slot.
    Applied(BoostSlot),
    /// The client could not verify the change. Refresh before retrying.
    Failed(String),
}

/// A boost dialog bound to a particular profile.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct ChannelBoost {
    /// The profile can administer existing prepaid giveaways.
    pub manages_giveaways: bool,
    /// Channel or supergroup to boost.
    pub channel: ChatId,
    /// Identifies one step so queued taps cannot authorize another step.
    pub revision: i64,
    /// Server data or pending operation.
    pub step: BoostStep,
}

/// An intent scoped to the visible boost dialog.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum BoostAction {
    /// Act on a prepaid prize from this panel revision.
    Giveaway(i64, crate::GiveawayAction),
    /// Load boost slots for this profile.
    Open(ChatId),
    /// Choose a slot from the given revision.
    Select(i64, i32),
    /// Submit the reviewed assignment once.
    Confirm(i64),
    /// Reload current assignments without applying a boost.
    Refresh(i64),
    /// Dismiss this revision.
    Close(i64),
}
