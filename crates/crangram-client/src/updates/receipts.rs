//! Request identities and the message IDs assigned by Telegram in an update batch.
use crangram_tl::api::enums;

pub(crate) fn items(value: &enums::Updates) -> &[enums::Update] {
    match value {
        enums::Updates::Updates(u) => &u.updates,
        enums::Updates::Combined(u) => &u.updates,
        enums::Updates::UpdateShort(u) => std::slice::from_ref(&u.update),
        _ => &[],
    }
}

pub(crate) fn has_mappings(response: &enums::Updates) -> bool {
    items(response)
        .iter()
        .any(|item| matches!(item, enums::Update::MessageId(_)))
}

// An album needs one distinct positive queue ID per submitted random ID.
pub(crate) fn receipt_ids(sent: &[i64], response: &enums::Updates) -> Option<Vec<i32>> {
    if !matches!(
        response,
        enums::Updates::Updates(_) | enums::Updates::Combined(_)
    ) {
        return None;
    }
    let updates = items(response);
    let mut ids = Vec::with_capacity(sent.len());
    for random_id in sent {
        let mut matches = updates.iter().filter_map(|update| match update {
            enums::Update::MessageId(v) if v.random_id == *random_id => Some(v.id),
            _ => None,
        });
        let id = matches.next()?;
        if id <= 0
            || ids.contains(&id)
            || matches.next().is_some()
            || updates.iter().any(|item| {
                matches!(item, enums::Update::MessageId(other)
                if other.id == id && other.random_id != *random_id)
            })
        {
            return None;
        }
        ids.push(id);
    }
    (!ids.is_empty()).then_some(ids)
}
