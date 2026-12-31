//! A collectible with private fields to exercise public rendering.
use crangram_tl::api::{enums, types};

pub(crate) fn collectible() -> enums::StarGift {
    enums::StarGift::Unique(Box::new(types::StarGiftUnique {
        require_premium: false,
        resale_ton_only: false,
        theme_available: false,
        burned: false,
        crafted: false,
        onchain_sale: false,
        fixed_sale: false,
        my_sale: false,
        offer_min_amount: None,
        fee_bps: None,
        id: 45,
        gift_id: 12,
        title: "Tulip".into(),
        slug: "private-slug".into(),
        num: 16,
        owner_id: None,
        owner_name: Some("private".into()),
        owner_address: Some("private-wallet".into()),
        attributes: vec![],
        availability_issued: 52,
        availability_total: 81,
        gift_address: Some("private-address".into()),
        resell_amount: None,
        released_by: None,
        value_amount: None,
        value_currency: None,
        value_usd_amount: None,
        theme_peer: None,
        peer_color: None,
        host_id: None,
        offer_min_stars: None,
        craft_chance_permille: None,
    }))
}
