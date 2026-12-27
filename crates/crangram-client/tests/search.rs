//! Integration coverage for Telegram search pages.

use crangram_client::{ChatSearchHit, InChatSearchState, SearchPhase};

fn hit(message_id: i64) -> ChatSearchHit {
    ChatSearchHit {
        message_id,
        sender_name: String::new(),
        preview: format!("match {message_id}"),
        time_label: String::new(),
    }
}

fn pending() -> InChatSearchState {
    InChatSearchState {
        query: "match".into(),
        phase: SearchPhase::Loading,
        hits: vec![hit(999)].into(),
        next_offset: None,
        total_count: 1,
    }
}

#[test]
fn server_pages_replace_cached_hits_then_append_only_older_matches() {
    let mut search = pending();
    search.apply_page((51..=100).map(hit).collect(), 100);
    assert_eq!(search.hits.len(), 50);
    assert_eq!(search.hits[0].message_id, 100);
    assert_eq!(search.next_offset.map(core::num::NonZeroI32::get), Some(51));
    assert_eq!(search.total_count, 100);
    assert_eq!(search.phase, SearchPhase::Ready);
    search.phase = SearchPhase::Loading;
    search.apply_page(
        (2..=51)
            .map(hit)
            .chain([hit(50), hit(-1), hit(0)])
            .collect(),
        100,
    );
    assert_eq!(search.hits.len(), 99);
    assert_eq!(search.next_offset.map(core::num::NonZeroI32::get), Some(2));
    search.phase = SearchPhase::Loading;
    search.apply_page(vec![hit(1)], 100);
    assert_eq!(*search.hits, (1..=100).rev().map(hit).collect::<Vec<_>>());
    assert_eq!(search.next_offset, None);
}

#[test]
fn repeated_and_empty_pages_end_paging_when_the_server_count_is_stale() {
    for page in [vec![], vec![hit(5), hit(6)]] {
        let mut search = pending();
        search.apply_page(vec![hit(5)], 10);
        search.phase = SearchPhase::Loading;
        search.apply_page(page, 10);
        assert_eq!(*search.hits, vec![hit(5)]);
        assert_eq!(search.next_offset, None);
        assert_eq!(search.total_count, 1);
        search.apply_page(vec![hit(3)], 10);
        assert_eq!(*search.hits, vec![hit(5)]);
    }
}
