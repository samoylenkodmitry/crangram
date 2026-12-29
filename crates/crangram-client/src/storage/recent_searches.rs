//! Only ordered cloud dialog keys go to disk. A session owns the entire list.

use std::collections::HashSet;

use super::{
    ClientError, STORE_NAMESPACE, SessionRecord, blob_store, remove_and_flush, write_and_flush,
};
use crate::notification_link::environment_name;

fn key(session: &SessionRecord) -> Option<String> {
    let owner = session.user_id?;
    session.auth_key.as_ref()?;
    Some(format!(
        "recent_v1_{}_{owner}",
        environment_name(session.env)
    ))
}

pub(crate) fn load_recent_searches(session: &SessionRecord) -> Result<Vec<i64>, ClientError> {
    let Some(key) = key(session) else {
        return Ok(Vec::new());
    };
    let Some(bytes) = blob_store().read(STORE_NAMESPACE, &key)? else {
        return Ok(Vec::new());
    };
    let (records, tail) = bytes.as_chunks::<{ size_of::<i64>() }>();
    if !tail.is_empty() {
        return Err(ClientError::InvalidState("incomplete search history"));
    }
    let mut seen = HashSet::new();
    Ok(records
        .iter()
        .copied()
        .map(i64::from_le_bytes)
        .filter(|id| seen.insert(*id))
        .collect())
}

pub(crate) fn save_recent_searches(
    session: &SessionRecord,
    ids: impl Iterator<Item = i64>,
) -> Result<(), ClientError> {
    let Some(key) = key(session) else {
        return Ok(());
    };
    let bytes: Vec<_> = ids.flat_map(i64::to_le_bytes).collect();
    if bytes.is_empty() {
        remove_and_flush(&key)
    } else {
        write_and_flush(&key, &bytes)
    }
}
