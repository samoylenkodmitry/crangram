//! Join replies describe the media available to this viewer.

use super::{
    Arc, ClientCommand, GetGroupCall, GetGroupCallStreamChannels, GroupCallJoinMode, JoinGroupCall,
    Mutex, Reply, SignedIn, TlDeserialize, TlSerialize, broadcast_at, enums, live_bytes, lock,
    open_broadcast, types, viewer,
};

const UNIFIED: &str = r#"{"stream":true,"rtmp":true}"#;

fn connection(data: &str, presentation: bool) -> enums::Update {
    enums::Update::GroupCallConnection(types::UpdateGroupCallConnection {
        presentation,
        params: types::DataJson { data: data.into() },
    })
}

fn updates(data: &str) -> Vec<u8> {
    enums::Updates::UpdateShort(types::UpdateShort {
        update: connection(data, false),
        date: 1_700_000_500,
    })
    .to_bytes()
}

pub(super) fn rtmp() -> Reply {
    Reply::Result(updates(UNIFIED))
}

fn channels() -> Reply {
    Reply::Result(
        types::phone::GroupCallStreamChannels {
            channels: vec![types::GroupCallStreamChannel {
                channel: 1,
                scale: 0,
                last_timestamp_ms: 120_000,
            }],
        }
        .to_bytes(),
    )
}

fn join(app: &mut SignedIn) {
    app.client.dispatch(ClientCommand::JoinGroupCall {
        mode: GroupCallJoinMode::ListenerViewer,
        invite_hash: None,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().group_call.busy));
}

#[test]
fn a_viewer_discovers_the_route_published_only_after_joining() {
    let mut joined = false;
    let mut app = SignedIn::new(move |data| {
        if GetGroupCall::from_bytes(data).is_ok() {
            return broadcast_at(joined.then_some(2));
        }
        if GetGroupCallStreamChannels::from_bytes(data).is_ok() {
            assert!(joined);
            return channels();
        }
        if JoinGroupCall::from_bytes(data).is_ok() {
            joined = true;
            return rtmp();
        }
        Reply::Silence
    });
    app.client.dispatch(open_broadcast());
    assert!(app.tick_until(|c| c.snapshot_ref().group_call.room.is_some()));
    join(&mut app);
    assert!(app.tick_until(|c| {
        let state = &c.snapshot_ref().group_call;
        !state.loading && !state.stream_channels_loading
    }));
    let state = &app.client.snapshot_ref().group_call;
    let room = state.room.as_ref().expect("room");
    assert_eq!(room.stream_dc_id, Some(2));
    assert!(room.can_watch_broadcast());
    assert!(state.error.is_none());
}

#[test]
fn the_main_connection_overrides_room_metadata_and_presentation_updates() {
    for (params, streams) in [
        (r#"{"stream":true}"#, true),
        (r#"{"rtmp":false,"stream":true}"#, true),
        (r#"{"transport":{}}"#, false),
    ] {
        let mut app = SignedIn::new(move |data| {
            if GetGroupCall::from_bytes(data).is_ok() {
                return broadcast_at(Some(2));
            }
            if GetGroupCallStreamChannels::from_bytes(data).is_ok() {
                return channels();
            }
            if JoinGroupCall::from_bytes(data).is_ok() {
                return Reply::Result(
                    enums::Updates::Updates(Box::new(types::Updates {
                        updates: vec![
                            connection(UNIFIED, true),
                            connection(params, false),
                            connection(UNIFIED, true),
                        ],
                        users: Vec::new(),
                        chats: Vec::new(),
                        date: 1_700_000_500,
                        seq: 1,
                    }))
                    .to_bytes(),
                );
            }
            Reply::Silence
        });
        app.client.dispatch(open_broadcast());
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .group_call
                .room
                .as_ref()
                .is_some_and(|r| r.live_edge_ms().is_some())
        }));
        join(&mut app);
        let room = app
            .client
            .snapshot_ref()
            .group_call
            .room
            .as_ref()
            .expect("room");
        assert!(room.joined && room.rtmp_stream);
        assert_eq!(room.can_watch_broadcast(), streams, "{params}");
        assert!(room.live_edge_ms().is_none(), "{params}");
    }
}

#[test]
fn quality_changes_leave_mixed_audio_and_the_paused_visit_in_place() {
    use crangram_client::{BroadcastIntent, BroadcastQuality, BroadcastSource};
    let mut app = SignedIn::new(move |data| {
        if GetGroupCall::from_bytes(data).is_ok() {
            return broadcast_at(Some(2));
        }
        if JoinGroupCall::from_bytes(data).is_ok() {
            return Reply::Result(updates(r#"{"stream":true}"#));
        }
        if GetGroupCallStreamChannels::from_bytes(data).is_ok() {
            return channels();
        }
        if let Ok(req) = crangram_tl::api::functions::upload::GetFile::from_bytes(data)
            && let enums::InputFileLocation::InputGroupCallStream(part) = req.location
        {
            assert!(part.video_quality.is_none() && part.video_channel.is_none());
        }
        Reply::Silence
    });
    app.client.dispatch(open_broadcast());
    assert!(app.tick_until(|c| c.snapshot_ref().group_call.room.is_some()));
    join(&mut app);
    let call = app
        .client
        .snapshot_ref()
        .group_call
        .room
        .as_ref()
        .expect("room")
        .call_ref;
    app.client.dispatch(ClientCommand::WatchBroadcast(call));
    assert!(app.tick_until(|c| c.snapshot_ref().group_call.broadcast.is_some()));
    let generation = app
        .client
        .snapshot_ref()
        .group_call
        .broadcast
        .as_ref()
        .expect("broadcast")
        .generation;
    app.client.dispatch(ClientCommand::SetBroadcastIntent {
        generation,
        intent: BroadcastIntent::Pause,
    });
    app.client.dispatch(ClientCommand::SelectBroadcastQuality {
        generation,
        quality: BroadcastQuality::Medium,
    });
    app.client.dispatch(ClientCommand::SelectBroadcastQuality {
        generation: generation.wrapping_sub(1),
        quality: BroadcastQuality::High,
    });
    app.client.dispatch(ClientCommand::SelectBroadcastSource {
        generation,
        source: BroadcastSource::AudioOnly,
    });
    app.client.dispatch(ClientCommand::SelectBroadcastQuality {
        generation,
        quality: BroadcastQuality::Low,
    });
    app.client.tick();
    let active = app
        .client
        .snapshot_ref()
        .group_call
        .broadcast
        .as_ref()
        .expect("same session");
    assert_eq!(active.generation, generation);
    assert_eq!(active.quality, BroadcastQuality::Medium);
    assert_eq!(active.intent, BroadcastIntent::Pause);
    assert_eq!(active.source, BroadcastSource::AudioOnly);
}

#[test]
fn a_lost_join_retries_the_exact_missing_part_without_replaying_the_current_part() {
    for error in ["GROUPCALL_JOIN_MISSING", "GROUPCALL_FORBIDDEN"] {
        let times = Arc::new(Mutex::new(Vec::new()));
        let sent = Arc::clone(&times);
        let mut app = viewer(move |at| {
            let mut times = lock(&sent);
            times.push(at);
            match times.len() {
                2 => Reply::Error(400, error.into()),
                _ => live_bytes(0),
            }
        });
        assert!(app.tick_until(|c| {
            let state = &c.snapshot_ref().group_call;
            state.error.is_some() || state.broadcast.as_ref().is_some_and(|p| p.next.is_some())
        }));
        assert_eq!(&*lock(&times), &[118_000, 119_000, 119_000]);
        let state = &app.client.snapshot_ref().group_call;
        let playback = state.broadcast.as_ref().expect("recovered");
        assert_eq!(playback.current.as_ref().expect("current").at_ms, 118_000);
        assert_eq!(playback.next.as_ref().expect("next").at_ms, 119_000);
        assert!(state.room.as_ref().expect("room").self_muted);
    }
}

#[test]
fn successive_join_rejections_stop_until_the_viewer_acts() {
    let attempts = Arc::new(Mutex::new(0));
    let sent = Arc::clone(&attempts);
    let mut app = viewer(move |_| {
        let mut count = lock(&sent);
        *count += 1;
        assert!(*count <= 2, "repeated join without progress");
        Reply::Error(400, "GROUPCALL_FORBIDDEN".into())
    });
    assert!(app.tick_until(|c| c.snapshot_ref().group_call.error.is_some()));
    assert_eq!(*lock(&attempts), 2);
    let state = &app.client.snapshot_ref().group_call;
    assert!(state.broadcast.is_none() && !state.busy);
    assert!(!state.room.as_ref().expect("room").joined);
}
