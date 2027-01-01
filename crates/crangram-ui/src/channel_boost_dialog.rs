//! Profile action for assigning one account boost.
use crangram_client::{BoostAction, BoostSlot, BoostStep, ChatId, schedule_now};
use cranpose::{
    prelude::{Modifier, Text, composable},
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    payment_receipt::InvoiceDialog,
    presentation::ChannelBoostViewModel,
    schedule_picker::delivery_label,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton},
};

mod giveaway;
pub(crate) use giveaway::{PurchaseDetails, label as giveaway_label};

type Boosts = Handle<ChannelBoostViewModel>;

#[composable]
pub(crate) fn ChannelBoostDialog(
    vm: Boosts,
    channel: ChatId,
    title: String,
    palette: CrangramPalette,
) {
    let Some(panel) = vm
        .get()
        .state()
        .collectAsStateWithLifecycle()
        .get()
        .filter(|p| p.channel == channel)
    else {
        return;
    };
    let revision = panel.revision;
    let close = Callback::new(move || vm.get().on_action(BoostAction::Close(revision)));
    InvoiceDialog("channel-boost", palette, close.clone(), move || {
        Text(
            if matches!(panel.step, BoostStep::Giveaway(_)) {
                format!("Giveaway · {title}")
            } else {
                format!("Boost {title}")
            },
            Modifier::empty(),
            text_style(18.0, FontWeight::BOLD, palette.text_primary),
        );
        match &panel.step {
            BoostStep::Giveaway(step) => giveaway::Content(step, revision, vm, palette),
            BoostStep::Loading => Note("Checking your boosts…".into(), palette),
            BoostStep::Applying => Note("Checking the assignment…".into(), palette),
            BoostStep::Failed(error) => Note(error.clone(), palette),
            BoostStep::Choose(slots) => {
                if panel.manages_giveaways {
                    PillButton(
                        "Giveaways".into(),
                        palette.surface,
                        palette.accent_text,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("giveaways-open"),
                        move || {
                            vm.get().on_action(BoostAction::Giveaway(
                                revision,
                                crangram_client::GiveawayAction::Open,
                            ));
                        },
                    );
                }
                if slots.is_empty() {
                    Note("This account has no active boosts.".into(), palette);
                }
                for slot in slots {
                    Choice(slot, channel, revision, vm, palette);
                }
            }
            BoostStep::Review(slot) => {
                let question = slot.name.as_ref().map_or_else(
                    || format!("Use one available boost for {title}?"),
                    |source| format!("Move one boost from {source} to {title}?"),
                );
                Note(question, palette);
                Note(
                    format!(
                        "Expires {}. Telegram may limit how soon you can move this boost again.",
                        delivery_label(slot.expires)
                    ),
                    palette,
                );
                PillButton(
                    if slot.assigned.is_some() {
                        "Move boost"
                    } else {
                        "Apply boost"
                    }
                    .into(),
                    palette.accent,
                    palette.text_on_accent,
                    Modifier::empty().fill_max_width().test_tag("boost-confirm"),
                    move || vm.get().on_action(BoostAction::Confirm(revision)),
                );
            }
            BoostStep::Applied(slot) => {
                Note(
                    format!("Boost applied until {}.", delivery_label(slot.expires)),
                    palette,
                );
                Cooldown(slot, palette);
            }
        }
        if matches!(
            panel.step,
            BoostStep::Choose(_) | BoostStep::Failed(_) | BoostStep::Applied(_)
        ) {
            PillButton(
                "Refresh".into(),
                palette.surface,
                palette.accent_text,
                Modifier::empty().fill_max_width().test_tag("boost-refresh"),
                move || vm.get().on_action(BoostAction::Refresh(revision)),
            );
        }
        let dismiss = close.clone();
        PillButton(
            if matches!(
                panel.step,
                BoostStep::Review(_)
                    | BoostStep::Giveaway(
                        crangram_client::GiveawayStep::Review(_)
                            | crangram_client::GiveawayStep::PurchaseReview(_)
                    )
            ) {
                "Cancel"
            } else {
                "Close"
            }
            .into(),
            palette.surface,
            palette.accent_text,
            Modifier::empty().fill_max_width().test_tag("boost-close"),
            move || dismiss.call(),
        );
    });
}

#[composable]
fn Choice(slot: &BoostSlot, channel: ChatId, revision: i64, vm: Boosts, palette: CrangramPalette) {
    let label = if slot.assigned == Some(channel) {
        "Already boosting this chat"
    } else if slot.assigned.is_some() {
        slot.name.as_deref().unwrap_or("Assigned to another chat")
    } else {
        "Available boost"
    };
    Note(
        format!("{label}\nExpires {}", delivery_label(slot.expires)),
        palette,
    );
    Cooldown(slot, palette);
    if slot.can_assign(channel, schedule_now()) {
        let id = slot.slot;
        PillButton(
            if slot.assigned.is_some() {
                "Review transfer"
            } else {
                "Review boost"
            }
            .into(),
            palette.surface,
            palette.accent_text,
            Modifier::empty()
                .fill_max_width()
                .test_tag(format!("boost-select-{id}")),
            move || vm.get().on_action(BoostAction::Select(revision, id)),
        );
    }
}

#[composable]
fn Cooldown(slot: &BoostSlot, palette: CrangramPalette) {
    if let Some(until) = slot
        .cooldown_until
        .filter(|at| i64::from(*at) > schedule_now())
    {
        Note(format!("Can move after {}", delivery_label(until)), palette);
    }
}

#[composable]
fn Note(text: String, palette: CrangramPalette) {
    Text(
        text,
        Modifier::empty(),
        text_style(14.0, FontWeight::NORMAL, palette.text_primary),
    );
}
