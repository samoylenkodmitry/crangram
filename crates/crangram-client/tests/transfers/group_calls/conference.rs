//! Exercise membership recovery through the public client with no network or recording.
use std::{net::SocketAddr, sync::Arc};

use crangram_client::{ClientCommand, ConferenceCamera};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::phone, types},
};
use cranpose_services::{
    DnsLookupHandle, SocketError, SocketProvider, SocketProviderRef, TcpStreamHandle,
    UdpReadListener, UdpSocket, UdpSocketHandle, set_platform_sockets, sockets,
};

use super::{Reply, SignedIn, sample_group_call};

struct RoomSockets(SocketProviderRef);

impl SocketProvider for RoomSockets {
    fn resolve(&self, host: &str, port: u16) -> Result<DnsLookupHandle, SocketError> {
        self.0.resolve(host, port)
    }

    fn connect_tcp(&self, addr: SocketAddr) -> Result<TcpStreamHandle, SocketError> {
        self.0.connect_tcp(addr)
    }

    fn bind_udp(&self, _: SocketAddr) -> Result<UdpSocketHandle, SocketError> {
        Err(SocketError::Unsupported)
    }

    fn bind_routed_udp(&self, _: SocketAddr) -> Result<UdpSocketHandle, SocketError> {
        Ok(UdpSocketHandle::new(QuietRoom))
    }
}

struct QuietRoom;

impl UdpSocket for QuietRoom {
    fn on_readable(&mut self, _: UdpReadListener) -> Result<(), SocketError> {
        Ok(())
    }

    fn try_send_to(&mut self, _: &[u8], _: SocketAddr) -> Result<usize, SocketError> {
        panic!("a mute request needs no media packets")
    }

    fn try_recv_from(&mut self, _: &mut [u8]) -> Result<(usize, SocketAddr), SocketError> {
        Err(SocketError::WouldBlock)
    }

    fn local_addr(&self) -> Option<SocketAddr> {
        Some(SocketAddr::from(([192, 0, 2, 10], 49000)))
    }
}

fn updates(updates: Vec<enums::Update>) -> Reply {
    Reply::Result(
        enums::Updates::Updates(Box::new(types::Updates {
            updates,
            users: vec![],
            chats: vec![],
            date: 1_700_000_500,
            seq: 0,
        }))
        .to_bytes(),
    )
}

fn page(call: enums::InputGroupCall, sub_chain_id: i32, blocks: Vec<Vec<u8>>) -> enums::Update {
    enums::Update::GroupCallChainBlocks(Box::new(types::UpdateGroupCallChainBlocks {
        call,
        sub_chain_id,
        next_offset: i32::try_from(blocks.len()).expect("small page"),
        blocks,
    }))
}

fn joined(join: phone::JoinGroupCall) -> Reply {
    assert!(join.muted && join.video_stopped);
    let mut block = join.block.expect("conference membership proposal");
    // Telegram increments the constructor ID of each returned chain block.
    let kind = u32::from_le_bytes(block[..4].try_into().expect("block constructor"));
    block[..4].copy_from_slice(&(kind + 1).to_le_bytes());
    let answer = serde_json::json!({
        "transport": {
            "ufrag": "test", "pwd": "offline-room-test-password",
            "fingerprints": [{"hash": "sha-256", "fingerprint": "offline"}],
            "candidates": [{
                "component": 1, "protocol": "udp", "ip": "192.0.2.20", "port": 49001,
                "foundation": "1", "type": "host", "priority": 12345,
            }],
        },
    });
    updates(vec![
        page(join.call.clone(), 0, vec![block]),
        page(join.call, 1, vec![]),
        enums::Update::GroupCallConnection(types::UpdateGroupCallConnection {
            presentation: false,
            params: types::DataJson {
                data: answer.to_string(),
            },
        }),
    ])
}

fn server(data: &[u8]) -> Reply {
    if phone::CreateConferenceCall::from_bytes(data).is_ok() {
        let mut call = sample_group_call(None, false, None);
        if let enums::GroupCall::GroupCall(room) = &mut call {
            room.conference = true;
            room.stream_dc_id = None;
        }
        return updates(vec![enums::Update::GroupCall(types::UpdateGroupCall {
            live_story: false,
            peer: None,
            call,
        })]);
    }
    if let Ok(req) = phone::GetGroupCallChainBlocks::from_bytes(data) {
        assert_eq!((req.sub_chain_id, req.offset, req.limit), (0, -1, 1));
        return updates(vec![page(req.call, 0, vec![])]);
    }
    if let Ok(join) = phone::JoinGroupCall::from_bytes(data) {
        return joined(join);
    }
    if let Ok(edit) = phone::EditGroupCallParticipant::from_bytes(data) {
        assert_eq!(edit.muted, Some(true));
        return Reply::Error(400, "GROUPCALL_FORBIDDEN".into());
    }
    Reply::Silence
}

#[test]
fn a_failed_membership_refresh_recovers_without_rejoining_or_leaving_a_banner() {
    let mut first = true;
    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = phone::GetGroupCallChainBlocks::from_bytes(data)
            && req.offset >= 0
        {
            assert_eq!(req.limit, 50);
            match req.sub_chain_id {
                0 => {
                    assert_eq!(req.offset, 1);
                    if std::mem::take(&mut first) {
                        return Reply::Error(500, "INTERNAL".into());
                    }
                }
                1 => assert_eq!(req.offset, 0),
                _ => panic!("unexpected chain"),
            }
            return updates(vec![enums::Update::GroupCallChainBlocks(Box::new(
                types::UpdateGroupCallChainBlocks {
                    call: req.call,
                    sub_chain_id: req.sub_chain_id,
                    next_offset: req.offset,
                    blocks: vec![],
                },
            ))]);
        }
        server(data)
    });
    app.client.dispatch(ClientCommand::CreateConferenceCall);
    assert!(app.tick_until(|c| c.snapshot_ref().group_call.room.is_some()));
    app.client.dispatch(ClientCommand::JoinConferenceChat);
    assert!(app.tick_until(|c| c.snapshot_ref().group_call.joined_conference().is_some()));
    let chat = app
        .client
        .snapshot_ref()
        .group_call
        .joined_conference()
        .expect("joined");
    let visit = chat.visit;
    assert_eq!(
        chat.verification,
        Some(crangram_client::ConferenceVerification::Commitments(0))
    );
    app.client.dispatch(ClientCommand::RefreshConference(visit));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .joined_conference()
            .is_some_and(|chat| chat.refresh_delayed)
    }));
    assert!(app.client.snapshot_ref().group_call.error.is_none());
    app.client.dispatch(ClientCommand::RefreshConference(visit));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .joined_conference()
            .is_some_and(|chat| chat.visit == visit && !chat.refresh_delayed)
    }));
    assert!(app.client.snapshot_ref().group_call.error.is_none());
}

#[test]
fn rejected_mute_rejoins_audio_without_reopening_capture_or_accepting_old_refreshes() {
    let mut app = SignedIn::new(server);
    set_platform_sockets(Arc::new(RoomSockets(sockets())));
    app.client.dispatch(ClientCommand::CreateConferenceCall);
    assert!(app.tick_until(|c| c.snapshot_ref().group_call.room.is_some()));
    app.client.dispatch(ClientCommand::JoinConferenceAudio);
    assert!(app.tick_until(|c| c.snapshot_ref().group_call.audio.is_some()));
    let visit = app
        .client
        .snapshot_ref()
        .group_call
        .audio
        .expect("first audio session")
        .visit;
    app.client.dispatch(ClientCommand::SetRoomMicrophone {
        visit,
        enabled: false,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .audio
            .is_some_and(|s| s.visit != visit)
    }));
    let current = &app.client.snapshot_ref().group_call;
    let audio = current.audio.expect("replacement audio session");
    assert_eq!(current.conference_draft_visit, Some(visit));
    assert_eq!(
        current.joined_conference().expect("joined").visit,
        audio.visit
    );
    assert!(!audio.microphone && !audio.changing);
    assert!(matches!(audio.camera, None | Some(ConferenceCamera::Off)));
    assert!(current.room.as_ref().is_some_and(|r| r.self_muted));
    assert!(current.error.is_none());
    app.client.dispatch(ClientCommand::RefreshConference(visit));
    app.client.dispatch(ClientCommand::CloseGroupCallSheet);
    assert!(
        app.client
            .snapshot_ref()
            .group_call
            .conference_draft_visit
            .is_none()
    );
    app.client
        .dispatch(ClientCommand::RefreshConference(audio.visit));
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .group_call
            .joined_conference()
            .is_none()
    );
}
