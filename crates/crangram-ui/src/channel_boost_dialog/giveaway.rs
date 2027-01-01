//! Pick the audience and time before reviewing an already paid prize.

use crangram_client::{
    BoostAction, GiveawayAction, GiveawayOptions, GiveawayPrize, GiveawayStep, GiveawayTerms,
    PrepaidGiveaway, schedule_now,
};
use cranpose::prelude::{Modifier, composable, key, rememberMutableStateOf};

mod audience;
mod channels;
use super::{Boosts, Note};
use crate::{
    schedule_picker::{SchedulePicker, delivery_label},
    theme::CrangramPalette,
    widgets::{CheckOption, PillButton, PillButtonEnabled},
};

fn label(p: PrepaidGiveaway) -> String {
    let n = p.quantity;
    let winners = if n == 1 { "winner" } else { "winners" };
    match p.prize {
        GiveawayPrize::Premium(months) => {
            let unit = if months == 1 { "month" } else { "months" };
            format!("{n} {winners} · {months} {unit} of Premium each")
        }
        GiveawayPrize::Stars(stars) => format!("{n} {winners} · {stars} Stars total"),
    }
}

#[composable]
pub(super) fn Content(step: &GiveawayStep, revision: i64, vm: Boosts, palette: CrangramPalette) {
    let act = move |a| vm.get().on_action(BoostAction::Giveaway(revision, a));
    match step {
        GiveawayStep::Loading => Note("Checking prepaid giveaways…".into(), palette),
        GiveawayStep::Starting => Note("Starting the giveaway…".into(), palette),
        GiveawayStep::Published => Note("Telegram published the giveaway.".into(), palette),
        GiveawayStep::Choose(prizes) => {
            if prizes.is_empty() {
                Note("This chat has no prepaid giveaways.".into(), palette);
            }
            for prize in prizes {
                let id = prize.id;
                Note(label(*prize), palette);
                PillButton(
                    "Set up giveaway".into(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("giveaway-pick-{id}")),
                    move || act(GiveawayAction::Select(id)),
                );
            }
        }
        GiveawayStep::Setup(prize, options) => {
            key(revision, || Setup(*prize, options, revision, vm, palette));
        }
        GiveawayStep::Review(review) => {
            Note(label(review.prepaid), palette);
            Note(
                format!("Ends {}", delivery_label(review.terms.until)),
                palette,
            );
            Note(
                if review.terms.new_members_only {
                    "New members only"
                } else {
                    "All members"
                }
                .into(),
                palette,
            );
            Note(
                if review.terms.show_winners {
                    "Winners will be public"
                } else {
                    "Winners will stay private"
                }
                .into(),
                palette,
            );
            audience::Summary(&review.terms, palette);
            Note(
                "This uses the prepaid prize and publishes a post in this chat.".into(),
                palette,
            );
            PillButton(
                "Start giveaway".into(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("giveaway-launch"),
                move || act(GiveawayAction::Launch),
            );
        }
    }
}

#[composable]
fn Setup(
    prize: PrepaidGiveaway,
    options: &GiveawayOptions,
    revision: i64,
    vm: Boosts,
    palette: CrangramPalette,
) {
    let limit = options.period;
    let end = rememberMutableStateOf(|| None::<i32>);
    let choosing = rememberMutableStateOf(|| false);
    let new_only = rememberMutableStateOf(|| false);
    let public = rememberMutableStateOf(|| false);
    Note(label(prize), palette);
    if choosing.get() {
        SchedulePicker(
            end.get(),
            palette,
            move || choosing.set(false),
            move |at| {
                end.set(Some(at));
                choosing.set(false);
            },
        );
    }
    PillButton(
        end.get()
            .map_or_else(|| "Choose end time".into(), delivery_label),
        palette.surface,
        palette.accent_text,
        Modifier::empty().fill_max_width().test_tag("giveaway-date"),
        move || choosing.set(true),
    );
    let now = schedule_now();
    let valid = end
        .get()
        .is_some_and(|t| (1..=i64::from(limit)).contains(&(i64::from(t) - now)));
    if !valid && let Ok(last) = i32::try_from(now + i64::from(limit)) {
        Note(
            format!("Pick a future time by {}", delivery_label(last)),
            palette,
        );
    }
    CheckOption(
        "New members only".into(),
        "giveaway-new",
        new_only.get(),
        palette,
        move |value| new_only.set(value),
    );
    CheckOption(
        "Show winners publicly".into(),
        "giveaway-public",
        public.get(),
        palette,
        move |value| public.set(value),
    );
    let audience = audience::Fields(options, palette);
    PillButtonEnabled(
        "Review giveaway".into(),
        palette.accent,
        palette.text_on_accent,
        valid,
        Modifier::empty()
            .fill_max_width()
            .test_tag("giveaway-review"),
        move || {
            if let Some(until) = end.get() {
                let terms = GiveawayTerms {
                    until,
                    new_members_only: new_only.get(),
                    show_winners: public.get(),
                    countries: audience.countries.get(),
                    channels: audience.channels.get(),
                    prize_description: audience.description.with_text(|value| {
                        let text = value.trim();
                        (!text.is_empty()).then(|| text.to_owned())
                    }),
                };
                vm.get().on_action(BoostAction::Giveaway(
                    revision,
                    GiveawayAction::Review(terms),
                ));
            }
        },
    );
}
