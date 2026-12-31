//! Account limits come from the active Telegram configuration.
use crangram_client::{AccountLimits, ClientCommand, LimitPair};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::help::GetAppConfig, types},
};

use super::support::{Reply, SignedIn};

pub(super) fn config(values: &[(&str, f64)]) -> Reply {
    let fields = values
        .iter()
        .map(|&(name, value)| types::JsonObjectValue {
            key: name.into(),
            value: enums::JsonValue::JsonNumber(types::JsonNumber { value }),
        })
        .collect();
    let config = enums::JsonValue::JsonObject(types::JsonObject { value: fields });
    Reply::Result(types::help::AppConfig { hash: 73, config }.to_bytes())
}

#[test]
fn configuration_compares_only_complete_unambiguous_limits_and_retries_failures() {
    let mut calls = 0;
    let mut app = SignedIn::new(move |q| {
        if GetAppConfig::from_bytes(q).is_err() {
            return Reply::Silence;
        }
        calls += 1;
        match calls {
            1 => Reply::Error(400, "CONFIG_UNAVAILABLE".into()),
            2 => config(&[
                ("dialogs_pinned_limit_default", 9.0),
                ("dialogs_pinned_limit_premium", 19.0),
                ("dialog_filters_limit_default", 3.5),
                ("dialog_filters_limit_premium", 7.0),
                ("channels_limit_default", 6.0),
                ("channels_public_limit_default", 1.0),
                ("channels_public_limit_default", 3.0),
                ("channels_public_limit_premium", 4.0),
                ("saved_gifs_limit_default", f64::INFINITY),
                ("saved_gifs_limit_premium", 0.0),
                ("stories_sent_weekly_limit_default", 7.0),
                ("stories_sent_weekly_limit_premium", 10.0),
                ("unknown_limit_premium", 5.0),
                ("upload_max_fileparts_default", 3.0),
                ("upload_max_fileparts_premium", 7.0),
            ]),
            3 => config(&[("dialogs_pinned_limit_default", 10.0)]),
            _ => panic!("duplicate request"),
        }
    });
    assert_eq!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .account_limits,
        AccountLimits::Hidden
    );
    app.client.dispatch(ClientCommand::LoadAccountLimits);
    app.client.dispatch(ClientCommand::LoadAccountLimits);
    assert!(app.tick_until(
        |c| c.snapshot_ref().self_extended_profile.account_limits == AccountLimits::Unavailable
    ));
    app.client.dispatch(ClientCommand::LoadAccountLimits);
    assert!(app.tick_until(|c| matches!(
        c.snapshot_ref().self_extended_profile.account_limits,
        AccountLimits::Available { .. }
    )));
    assert_eq!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .account_limits,
        AccountLimits::Available {
            premium: None,
            rows: vec![
                LimitPair::Count {
                    name: "Pinned chats",
                    standard: 9,
                    premium: 19
                },
                LimitPair::Count {
                    name: "Stories per week",
                    standard: 7,
                    premium: 10
                },
                LimitPair::Upload {
                    standard: 3 * 524288,
                    premium: 7 * 524288
                }
            ]
        }
    );
    app.client.dispatch(ClientCommand::LoadAccountLimits);
    assert!(app.tick_until(
        |c| c.snapshot_ref().self_extended_profile.account_limits == AccountLimits::Unavailable
    ));
}

#[test]
fn account_limits_use_the_signed_in_profile_for_both_plans() {
    for premium in [false, true] {
        let mut app = SignedIn::new(move |query| {
            if crangram_tl::api::functions::messages::GetDialogs::from_bytes(query).is_ok() {
                return super::support::user::account(premium);
            }
            if GetAppConfig::from_bytes(query).is_ok() {
                return config(&[
                    ("dialog_filters_limit_default", 15.0),
                    ("dialog_filters_limit_premium", 40.0),
                ]);
            }
            Reply::Silence
        });
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .profile
                .as_ref()
                .is_some_and(|profile| profile.username.is_some() || profile.premium)
        }));
        app.client.dispatch(ClientCommand::LoadAccountLimits);
        assert!(app.tick_until(|c|matches!(&c.snapshot_ref().self_extended_profile.account_limits,AccountLimits::Available{premium:Some(plan),..} if *plan==premium)));
    }
}

#[test]
fn disconnect_restores_the_option_to_retry_without_an_old_comparison() {
    let mut app = SignedIn::new(|query| {
        if GetAppConfig::from_bytes(query).is_ok() {
            return Reply::Disconnect;
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::LoadAccountLimits);
    assert!(app.tick_until(
        |c| c.snapshot_ref().self_extended_profile.account_limits == AccountLimits::Unavailable
    ));
}
