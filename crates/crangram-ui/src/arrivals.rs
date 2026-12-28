// Which messages of an open chat are new on the screen.

use std::collections::HashMap;

// More messages than this at once are a sync. They appear without a show.
const SHOW_AT_MOST: usize = 4;
const WINDOW: usize = 12;

/// Tells the messages that arrive while a chat is open from its history.
///
/// A message that this device sends has a random id until the server gives it one. Both ids belong
/// to one bubble, so the bubble keeps its place, its motion and its state.
#[derive(Debug, Default)]
pub(crate) struct Arrivals {
    // The newest ids of the last look, oldest first.
    seen: Vec<i64>,
    fresh: Vec<i64>,
    first_ids: HashMap<i64, i64>,
}

impl Arrivals {
    /// Looks at the ids of a chat, oldest first, and gives the number of messages that arrived
    /// since the last look.
    pub(crate) fn observe(&mut self, ids: impl DoubleEndedIterator<Item = i64>) -> usize {
        let mut now: Vec<i64> = ids.rev().take(WINDOW).collect();
        now.reverse();
        let seen = std::mem::replace(&mut self.seen, now);
        for (at, &old) in seen.iter().enumerate() {
            if !is_local(old) || self.seen.contains(&old) {
                continue;
            }
            let after = at
                .checked_sub(1)
                .map_or(Some(0), |before| self.position_after(seen[before]));
            if let Some(&id) = after.and_then(|after| self.seen.get(after))
                && !seen.contains(&id)
            {
                let first = self.first_id(old);
                self.first_ids.insert(id, first);
            }
        }
        let known = |id: &i64| seen.contains(id) || self.first_ids.contains_key(id);
        let arrived = self.seen.iter().rev().take_while(|id| !known(id)).count();
        if seen.is_empty() || arrived == self.seen.len() || arrived > SHOW_AT_MOST {
            return 0;
        }
        self.fresh
            .extend_from_slice(&self.seen[self.seen.len() - arrived..]);
        arrived
    }

    fn position_after(&self, id: i64) -> Option<usize> {
        let current = |now: &i64| *now == id || self.first_ids.get(now) == Some(&id);
        self.seen.iter().position(current).map(|at| at + 1)
    }

    /// The id under which the bubble of `id` first appeared.
    pub(crate) fn first_id(&self, id: i64) -> i64 {
        self.first_ids.get(&id).copied().unwrap_or(id)
    }

    /// Whether `id` arrived and nobody asked for it yet. A bubble that scrolls out and back does
    /// not play its entrance again.
    pub(crate) fn claim(&mut self, id: i64) -> bool {
        let Some(at) = self.fresh.iter().position(|fresh| *fresh == id) else {
            return false;
        };
        self.fresh.swap_remove(at);
        true
    }
}

fn is_local(id: i64) -> bool {
    i32::try_from(id).is_ok_and(i32::is_negative) || i32::try_from(id).is_err()
}
