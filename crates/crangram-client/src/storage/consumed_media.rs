//! Account-scoped receipts for one-time media. Never store a caption, file or download target.

use super::{
    ClientError, HashSet, STORE_NAMESPACE, SessionRecord, account_key, blob_store, write_and_flush,
};

pub(super) const PREFIX: &str = "consumed_media_v1";
type Receipt = (i64, i64);

#[derive(Default)]
pub(crate) struct ConsumedMedia {
    key: Option<String>,
    receipts: HashSet<Receipt>,
    changed: bool,
}

impl ConsumedMedia {
    pub(crate) fn forget_account(account: super::AccountKey) -> Result<(), ClientError> {
        super::remove_and_flush(&super::account_blob_key(account, PREFIX))
    }

    pub(crate) fn restore(session: &SessionRecord) -> Self {
        let mut state = Self::default();
        if session.account_key().is_some()
            && let Err(error) = state.ensure_ready(session)
        {
            log::warn!("Could not load one-time media receipts: {error}");
        }
        state
    }

    // Retry an unavailable store on an explicit open. Never overwrite an unreadable record.
    pub(crate) fn ensure_ready(&mut self, session: &SessionRecord) -> Result<(), ClientError> {
        if self.key.is_some() {
            return Ok(());
        }
        let key = account_key(session, PREFIX).ok_or(ClientError::InvalidState(
            "no active account for one-time media",
        ))?;
        self.changed = !self.receipts.is_empty();
        if let Some(bytes) = blob_store().read(STORE_NAMESPACE, &key)? {
            let (ids, tail) = bytes.as_chunks::<{ size_of::<i64>() }>();
            let (records, extra) = ids.as_chunks::<2>();
            if !tail.is_empty() || !extra.is_empty() {
                return Err(ClientError::InvalidState(
                    "incomplete one-time media receipt",
                ));
            }
            self.receipts.extend(
                records.iter().map(|&[chat, message]| {
                    (i64::from_le_bytes(chat), i64::from_le_bytes(message))
                }),
            );
        }
        self.key = Some(key);
        Ok(())
    }

    pub(crate) fn contains(&self, receipt: &Receipt) -> bool {
        self.receipts.contains(receipt)
    }

    pub(crate) fn insert(&mut self, receipt: Receipt) {
        self.changed |= self.receipts.insert(receipt);
    }

    // The viewer must never publish a frame before this write succeeds.
    pub(crate) fn begin_view(&mut self, receipt: Receipt) -> Result<(), ClientError> {
        if !self.receipts.insert(receipt) {
            return Err(ClientError::InvalidState("one-time media already consumed"));
        }
        self.changed = true;
        if let Err(error) = self.flush() {
            self.receipts.remove(&receipt);
            return Err(error);
        }
        Ok(())
    }

    // A history page or a remote read can expire several messages in one client step.
    pub(crate) fn flush(&mut self) -> Result<(), ClientError> {
        if !std::mem::take(&mut self.changed) {
            return Ok(());
        }
        let key = self.key.as_deref().ok_or(ClientError::InvalidState(
            "one-time media receipts unavailable",
        ))?;
        let bytes: Vec<_> = self
            .receipts
            .iter()
            .flat_map(|&(chat, message)| [chat, message])
            .flat_map(i64::to_le_bytes)
            .collect();
        write_and_flush(key, &bytes)
    }
}
