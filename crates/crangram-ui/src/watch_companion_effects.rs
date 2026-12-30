//! Background wearable companion bridge mounting `cranpose_services::wearable`
//! receiver registration, off-thread peer discovery, and phone-to-watch sync delivery.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

use coroflow::{Dispatchers, with_context};
use crangram_client::{
    ClientCommand, WATCH_PATH_SYNC, WatchLinkAvailability, WatchPeerSummary, WatchSyncMode,
    WatchSyncPayload, encode_watch_sync,
};
use cranpose::prelude::{DisposableEffect, LaunchedEffect, composable, remember};
use cranpose_coroflow::{Handle, StateFlowCollect};
use cranpose_services::{
    WearableError, WearableEvent, send_wearable_message, set_wearable_receiver, wearable_peers,
};

use crate::data::AppServices;

type IncomingPacket = (String, String, Vec<u8>);

#[derive(Clone)]
struct IncomingWatchQueue {
    events: Arc<Mutex<Vec<IncomingPacket>>>,
    revision: Arc<AtomicU64>,
}

impl IncomingWatchQueue {
    fn new() -> Self {
        Self {
            events: Arc::new(Mutex::new(Vec::new())),
            revision: Arc::new(AtomicU64::new(0)),
        }
    }

    fn push(&self, peer: String, path: String, data: Vec<u8>) {
        if let Ok(mut guard) = self.events.lock() {
            if guard.len() < 32 {
                guard.push((peer, path, data));
            }
            self.revision.fetch_add(1, Ordering::AcqRel);
        }
    }

    fn drain(&self) -> Vec<IncomingPacket> {
        self.events
            .lock()
            .map_or_default(|mut guard| std::mem::take(&mut *guard))
    }
}

/// Discovers paired watches on a background thread and updates client state.
pub(crate) async fn refresh_watch_peers_async(services: Handle<AppServices>) {
    let result = with_context(
        &Dispatchers::default_pool(),
        async move { wearable_peers() },
    )
    .await;
    let Ok(peers_result) = result else {
        return;
    };
    let (availability, peers) = match peers_result {
        Ok(list) => (
            WatchLinkAvailability::Available,
            list.into_iter()
                .map(|p| WatchPeerSummary {
                    id: p.id,
                    name: p.name,
                    has_app: p.has_app,
                })
                .collect(),
        ),
        Err(WearableError::Unavailable) => (WatchLinkAvailability::Unavailable, Vec::new()),
        Err(WearableError::Failed(_)) => (WatchLinkAvailability::Available, Vec::new()),
    };
    let current = services.get().telegram.watch_companion().value();
    if current.availability != availability || current.peers != peers || current.error.is_some() {
        services
            .get()
            .telegram
            .dispatch(ClientCommand::UpdateWatchCompanionPeers {
                availability,
                peers,
            });
    }
}

/// Delivers `payload_bytes` to `target_peer` (or all connected peers with the watch
/// app installed) on a background thread and reports completion to the client.
async fn deliver_watch_push(
    services: Handle<AppServices>,
    seq: u64,
    target_peer: Option<String>,
    payload_bytes: Vec<u8>,
) {
    let outcome = with_context(&Dispatchers::default_pool(), async move {
        let peers = match wearable_peers() {
            Ok(peers) => peers,
            Err(WearableError::Unavailable) => return Ok(0usize),
            Err(WearableError::Failed(msg)) => return Err(msg),
        };
        let mut delivered = 0usize;
        let mut last_error = None;
        for peer in peers {
            if !peer.has_app {
                continue;
            }
            if let Some(ref target) = target_peer
                && &peer.id != target
            {
                continue;
            }
            match send_wearable_message(&peer.id, WATCH_PATH_SYNC, &payload_bytes) {
                Ok(()) => delivered = delivered.saturating_add(1),
                Err(err) => last_error = Some(err.to_string()),
            }
        }
        if delivered == 0
            && let Some(err) = last_error
        {
            return Err(err);
        }
        Ok(delivered)
    })
    .await;

    let Ok(delivery) = outcome else {
        return;
    };
    match delivery {
        Ok(delivered_peers) => {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::CompleteWatchSync {
                    seq,
                    delivered_peers,
                    error: None,
                });
        }
        Err(err) => {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::CompleteWatchSync {
                    seq,
                    delivered_peers: 0,
                    error: Some(err),
                });
        }
    }
}

#[composable]
pub(crate) fn WatchCompanionEffects(services: Handle<AppServices>) {
    let queue = remember(IncomingWatchQueue::new).with(|q| q.clone());
    let pending_rev = cranpose::prelude::rememberMutableStateOf(|| 0u64);
    let last_auto_key = cranpose::prelude::rememberMutableStateOf(|| None::<u64>);

    let queue_reg = queue.clone();
    DisposableEffect((), move |_| {
        let q = queue_reg.clone();
        set_wearable_receiver(Some(Arc::new(move |event: WearableEvent| {
            if let WearableEvent::Message { peer, path, data } = event {
                q.push(peer, path, data);
                pending_rev.set(q.revision.load(Ordering::Acquire));
            }
        })));
        cranpose::prelude::DisposableEffectResult::new(|| set_wearable_receiver(None))
    });

    // Drain any incoming watch commands whenever the receiver bumps revision.
    let incoming_rev = pending_rev.get();
    LaunchedEffect(incoming_rev, move |_| async move {
        for (peer, path, data) in queue.drain() {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::HandleWatchIncoming { peer, path, data });
        }
    });

    // Initial peer discovery on shell mount.
    LaunchedEffect((), move |_| async move {
        refresh_watch_peers_async(services).await;
    });

    let watch_state = services
        .get()
        .telegram
        .watch_companion()
        .collectAsStateWithLifecycle()
        .get();

    // Deliver explicit/queued push requests off-thread.
    let pending_seq = watch_state.pending_push.as_ref().map(|p| p.seq);
    let pending_push = watch_state.pending_push.clone();
    LaunchedEffect(pending_seq, move |_| async move {
        if let Some(push) = pending_push {
            deliver_watch_push(
                services,
                push.seq,
                push.target_peer,
                push.payload_bytes.as_slice().to_vec(),
            )
            .await;
        }
    });

    // Auto-sync when dialogs/unread change and at least one paired watch has the app.
    let has_watch_app = watch_state.peers.iter().any(|p| p.has_app);
    let auto_digest = if watch_state.sync_mode == WatchSyncMode::Enabled && has_watch_app {
        Some(snapshot_digest(&watch_state.latest_snapshot))
    } else {
        None
    };
    let latest_for_auto = watch_state.latest_snapshot.clone();
    LaunchedEffect(auto_digest, move |_| async move {
        let Some(digest) = auto_digest else {
            return;
        };
        if last_auto_key.get_non_reactive() == Some(digest) {
            return;
        }
        last_auto_key.set(Some(digest));
        let bytes = encode_watch_sync(&latest_for_auto);
        let _ = with_context(&Dispatchers::default_pool(), async move {
            if let Ok(peers) = wearable_peers() {
                for peer in peers.into_iter().filter(|p| p.has_app) {
                    let _ = send_wearable_message(&peer.id, WATCH_PATH_SYNC, &bytes);
                }
            }
        })
        .await;
    });
}

fn snapshot_digest(snapshot: &WatchSyncPayload) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mix = |h: &mut u64, byte: u8| {
        *h ^= u64::from(byte);
        *h = h.wrapping_mul(0x0100_0000_01b3);
    };
    for b in snapshot.total_unread.to_le_bytes() {
        mix(&mut hash, b);
    }
    for chat in &snapshot.chats {
        for b in chat.chat.stable_key().to_le_bytes() {
            mix(&mut hash, b);
        }
        for b in chat.unread_count.to_le_bytes() {
            mix(&mut hash, b);
        }
        for b in chat.last_message_id.to_le_bytes() {
            mix(&mut hash, b);
        }
        for b in chat.preview.as_bytes() {
            mix(&mut hash, *b);
        }
    }
    for reply in &snapshot.quick_replies {
        for b in reply.as_bytes() {
            mix(&mut hash, *b);
        }
    }
    hash
}
