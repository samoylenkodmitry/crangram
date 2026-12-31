//! Reaction alerts by sender (`L966`) and visible poll-vote creator alerts (`L462`)
//! backed by `account.getReactionsNotifySettings` and `account.setReactionsNotifySettings`.

use crangram_client::{NotifySettingsState, ReactionAlertAudience, ReactionsNotifyConfig};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, Text, VerticalAlignment,
        composable,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::NotifySettingsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::PillButtonEnabled,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReactionScopeRow {
    Messages,
    Stories,
    PollVotes,
}

impl ReactionScopeRow {
    const ALL: [Self; 3] = [Self::Messages, Self::Stories, Self::PollVotes];

    const fn label(self) -> &'static str {
        match self {
            Self::Messages => "Message Reactions",
            Self::Stories => "Story Reactions",
            Self::PollVotes => "Visible Poll Votes",
        }
    }

    const fn slug(self) -> &'static str {
        match self {
            Self::Messages => "messages",
            Self::Stories => "stories",
            Self::PollVotes => "poll-votes",
        }
    }

    const fn current(self, cfg: &ReactionsNotifyConfig) -> ReactionAlertAudience {
        match self {
            Self::Messages => cfg.messages,
            Self::Stories => cfg.stories,
            Self::PollVotes => cfg.poll_votes,
        }
    }

    fn with_audience(
        self,
        mut cfg: ReactionsNotifyConfig,
        next: ReactionAlertAudience,
    ) -> ReactionsNotifyConfig {
        match self {
            Self::Messages => cfg.messages = next,
            Self::Stories => cfg.stories = next,
            Self::PollVotes => cfg.poll_votes = next,
        }
        cfg
    }
}

#[composable]
pub(super) fn ReactionsNotifySubsection(
    state: &NotifySettingsState,
    vm: Handle<NotifySettingsViewModel>,
    palette: CrangramPalette,
) {
    let loaded = state.reactions_loaded;
    let loading = state.reactions_loading;
    let busy = state.reactions_busy || state.resetting;
    let config = state.reactions.clone();

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface_elevated)
            .rounded_corners(10.0)
            .padding(8.0)
            .test_tag("settings-reactions-notify-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let config_inner = config.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Reactions & Poll Vote Alerts",
                        Modifier::empty().weight(1.0),
                        text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    PillButtonEnabled(
                        if loading {
                            "Loading…"
                        } else if loaded {
                            "Refresh"
                        } else {
                            "Load"
                        }
                        .to_owned(),
                        palette.surface,
                        palette.accent_text,
                        !loading && !busy,
                        Modifier::empty().test_tag("settings-reactions-notify-load"),
                        move || vm.get().on_load_reactions(),
                    );
                },
            );

            for row in ReactionScopeRow::ALL {
                let row_cfg = config_inner.clone();
                let active = row.current(&row_cfg);
                Column(
                    Modifier::empty().fill_max_width(),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                    move || {
                        let cfg_click = row_cfg.clone();
                        Text(
                            row.label(),
                            Modifier::empty(),
                            text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
                        );
                        Row(
                            Modifier::empty().fill_max_width(),
                            RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                            move || {
                                for choice in ReactionAlertAudience::ALL {
                                    let selected = choice == active;
                                    let cfg_for_btn = cfg_click.clone();
                                    PillButtonEnabled(
                                        choice.label().to_owned(),
                                        if selected {
                                            palette.accent
                                        } else {
                                            palette.surface
                                        },
                                        if selected {
                                            palette.text_on_accent
                                        } else {
                                            palette.text_primary
                                        },
                                        !busy,
                                        Modifier::empty()
                                            .weight(1.0)
                                            .semantics(move |cfg| cfg.selected = Some(selected))
                                            .test_tag(format!(
                                                "settings-react-notify-{}-{}",
                                                row.slug(),
                                                choice.slug()
                                            )),
                                        move || {
                                            let next =
                                                row.with_audience(cfg_for_btn.clone(), choice);
                                            vm.get().on_update_reactions(next);
                                        },
                                    );
                                }
                            },
                        );
                    },
                );
            }

            Text(
                "Visible poll vote alerts notify creators only for public (non-anonymous) polls.",
                Modifier::empty().test_tag("settings-poll-vote-privacy-note"),
                text_style(11.0, FontWeight::NORMAL, palette.text_secondary),
            );
        },
    );
}
