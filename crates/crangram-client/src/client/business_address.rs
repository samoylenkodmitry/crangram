//! Only apply the reviewed location after a successful account.updateBusinessLocation.
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions::account, types},
};

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::{BusinessAddress, DirtySlices};

pub(super) fn update(
    c: &mut TelegramClient,
    previous: Option<BusinessAddress>,
    address: Option<BusinessAddress>,
) {
    super::extended_profile::submit_business_change(c, move |c| {
        if !c.self_extended_profile.loaded || previous != c.self_extended_profile.business_address {
            return Err("Reload your business address before saving.".into());
        }
        if previous == address {
            return Err("The business address has not changed.".into());
        }
        let pin = address.as_ref().and_then(BusinessAddress::pin);
        let req = account::UpdateBusinessLocation {
            address: address.as_ref().map(|a| a.address().to_owned()),
            geo_point: pin.map(|point| {
                let (lat, long) = point.degrees();
                enums::InputGeoPoint::InputGeoPoint(types::InputGeoPoint {
                    lat,
                    long,
                    accuracy_radius: None,
                })
            }),
        };
        tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &req,
            PendingRpc::UpdateBusinessAddress(address),
        )?;
        Ok(())
    });
}

pub(super) fn finish(c: &mut TelegramClient, address: Option<BusinessAddress>, body: &[u8]) {
    let state = &mut c.self_extended_profile;
    state.busy = false;
    if matches!(bool::from_bytes(body), Ok(true)) {
        state.status_message = Some(
            if address.is_some() {
                "Business address saved."
            } else {
                "Business address removed."
            }
            .into(),
        );
        state.business_address = address;
        state.error = None;
    } else {
        state.error = Some("Telegram declined the business address change.".into());
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}
