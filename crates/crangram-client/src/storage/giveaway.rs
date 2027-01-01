//! One outstanding payment reminder per account and channel. This record
//! cannot authorize a purchase. It contains no provider link or credentials.
use super::{
    AccountKey, ClientError, STORE_NAMESPACE, SliceReader, account_blob_key, blob_store,
    remove_and_flush, write_and_flush, write_string,
};
use crate::{ChatId, GiveawayPrize, GiveawayPurchase, invoice::price};

pub(super) fn prefix(account: AccountKey) -> String {
    format!("{}_", account_blob_key(account, "giveaway_payment_v1"))
}

// The normal multi-account sign-out removes this prefix in clear_account_blobs.
// Standalone logout and account deletion also discard local payment history.
pub(crate) fn forget_account(account: AccountKey) -> Result<(), ClientError> {
    let store = blob_store();
    let prefix = prefix(account);
    for key in store
        .list_keys(STORE_NAMESPACE)?
        .into_iter()
        .filter(|key| key.starts_with(&prefix))
    {
        store.remove(STORE_NAMESPACE, &key)?;
    }
    store.flush()?;
    Ok(())
}

fn key(account: AccountKey, chat: ChatId) -> Result<String, ClientError> {
    match chat {
        ChatId::Channel(id) if id > 0 => Ok(format!("{}{id}", prefix(account))),
        _ => Err(ClientError::InvalidState("missing giveaway channel")),
    }
}

pub(crate) struct Reminder {
    pub(crate) id: i64,
    pub(crate) prize: GiveawayPrize,
    pub(crate) winners: i32,
    pub(crate) until: i32,
    pub(crate) total: String,
}

fn decode(data: &[u8]) -> Result<Reminder, ClientError> {
    let mut reader = SliceReader::new(data);
    let id = reader.i64()?;
    let winners = reader.i32()?;
    let until = reader.i32()?;
    let prize = match reader.u8()? {
        1 => GiveawayPrize::Premium(reader.i32()?),
        2 => GiveawayPrize::Stars(reader.i64()?),
        _ => return Err(ClientError::InvalidState("unknown giveaway prize")),
    };
    let amount = reader.i64()?;
    let currency = reader.string()?;
    if id == 0
        || winners <= 0
        || until <= 0
        || amount <= 0
        || currency == "XTR"
        || matches!(
            prize,
            GiveawayPrize::Premium(..=0) | GiveawayPrize::Stars(..=0)
        )
        || reader.remaining() != 0
    {
        return Err(ClientError::InvalidState("invalid giveaway reminder"));
    }
    let total =
        price(&currency, amount).ok_or(ClientError::InvalidState("unknown giveaway currency"))?;
    Ok(Reminder {
        id,
        prize,
        winners,
        until,
        total,
    })
}

pub(crate) fn load(account: AccountKey, chat: ChatId) -> Result<Option<Reminder>, ClientError> {
    blob_store()
        .read(STORE_NAMESPACE, &key(account, chat)?)?
        .as_deref()
        .map(decode)
        .transpose()
}

// Flush before dispatch. An interrupted write must never permit a second order.
pub(crate) fn reserve(
    account: AccountKey,
    chat: ChatId,
    id: i64,
    purchase: &GiveawayPurchase,
) -> Result<(), ClientError> {
    if load(account, chat)?.is_some() {
        return Err(ClientError::InvalidState("unresolved giveaway payment"));
    }
    let offer = &purchase.offer;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&id.to_le_bytes());
    bytes.extend_from_slice(&offer.quantity.to_le_bytes());
    bytes.extend_from_slice(&purchase.terms.until.to_le_bytes());
    match offer.prize {
        GiveawayPrize::Premium(months) => {
            bytes.push(1);
            bytes.extend_from_slice(&months.to_le_bytes());
        }
        GiveawayPrize::Stars(stars) => {
            bytes.push(2);
            bytes.extend_from_slice(&stars.to_le_bytes());
        }
    }
    bytes.extend_from_slice(&offer.amount.to_le_bytes());
    write_string(&mut bytes, &offer.currency);
    write_and_flush(&key(account, chat)?, &bytes)
}

// A late result for an older order must never remove its successor.
pub(crate) fn clear(account: AccountKey, chat: ChatId, id: i64) -> Result<(), ClientError> {
    if !load(account, chat)?.is_some_and(|record| record.id == id) {
        return Err(ClientError::InvalidState("giveaway reminder changed"));
    }
    remove_and_flush(&key(account, chat)?)
}
