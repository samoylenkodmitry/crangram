//! Public regressions for RTP rotation, packet loss and video negotiation.

use crangram_voip::tgcalls::{
    BaselineH264Encoder, H264Depacketizer, IncomingVideoRtp, RtcpFeedbackEvent, RtpMarker,
    SrtpContext, SrtpRole, UnprotectOutcome, VideoRtpReorderer, VideoRxCodec, build_rtcp_nack,
    build_rtcp_pli, build_rtcp_remb, build_rtcp_rr, parse_rtcp_feedback, parse_rtp,
};
use dimpl::{KeyingMaterial, SrtpProfile};

fn build_rtp_with_extension(profile: u16, ext_bytes: &[u8]) -> Vec<u8> {
    let words = ext_bytes.len().div_ceil(4);
    let mut pkt = vec![0u8; 12 + 4 + words * 4 + 4];
    // V=2, X=1 (0x90), PT=96
    pkt[0] = 0x90;
    pkt[1] = 96;
    pkt[2..4].copy_from_slice(&42u16.to_be_bytes());
    pkt[4..8].copy_from_slice(&90_000u32.to_be_bytes());
    pkt[8..12].copy_from_slice(&0x1234_5678u32.to_be_bytes());
    pkt[12..14].copy_from_slice(&profile.to_be_bytes());
    pkt[14..16].copy_from_slice(&(words as u16).to_be_bytes());
    pkt[16..16 + ext_bytes.len()].copy_from_slice(ext_bytes);
    let payload_off = 16 + words * 4;
    pkt[payload_off..].copy_from_slice(&[0x65, 0x88, 0x84, 0x21]);
    pkt
}

#[test]
fn parses_one_byte_rfc5285_cvo_rotation_degrees() {
    for (cvo_bits, expected_deg) in [(0u8, 0i32), (1, 90), (2, 180), (3, 270)] {
        // Extension id=4, len=1 byte -> header byte = (4 << 4) | 0 = 0x40.
        let pkt = build_rtp_with_extension(0xBEDE, &[0x40, cvo_bits, 0x00, 0x00]);
        let rtp = parse_rtp(&pkt).expect("valid RTP");
        assert_eq!(rtp.cvo_rotation_deg(4), Some(expected_deg));
        assert_eq!(rtp.cvo_rotation_deg(5), None);
    }
}

#[test]
fn parses_two_byte_rfc5285_cvo_rotation_degrees() {
    // Two-byte header (0x1000): another ext (id=2, len=2), padding, then id=7, len=1, val=3 (270 deg).
    let pkt = build_rtp_with_extension(0x1000, &[2, 2, 0xAA, 0xBB, 0, 7, 1, 0b0000_1011]);
    let rtp = parse_rtp(&pkt).expect("valid RTP");
    assert_eq!(rtp.cvo_rotation_deg(7), Some(270));
}

#[test]
fn srtp_cvo_and_srtcp_feedback_round_trip() {
    let km = KeyingMaterial::new(&[0x5Au8; 60]);
    let mut client =
        SrtpContext::from_keying_material(&km, SrtpProfile::AES128_CM_SHA1_80, SrtpRole::Client)
            .expect("client srtp");
    let mut server =
        SrtpContext::from_keying_material(&km, SrtpProfile::AES128_CM_SHA1_80, SrtpRole::Server)
            .expect("server srtp");

    let wire_rtp = client
        .protect_rtp_with_cvo(
            0x1122_3344,
            102,
            90_000,
            RtpMarker::Set,
            Some((4, 3)),
            &[0x65, 1, 2],
        )
        .expect("protect_rtp_with_cvo");
    let mut scratch = Vec::new();
    let UnprotectOutcome::Rtp(rtp) = server
        .unprotect_rtp(&wire_rtp, &mut scratch)
        .expect("unprotect")
    else {
        panic!("expected RTP");
    };
    assert_eq!(rtp.cvo_rotation_deg(4), Some(270));
    assert_eq!(rtp.payload, &[0x65, 1, 2]);

    // Compound RTCP: PLI + REMB(1_200_000 bps)
    let pli = build_rtcp_pli(0xAAAA, 0xBBBB);
    let remb = build_rtcp_remb(0xAAAA, 0xBBBB, 1_200_000);
    let mut compound = Vec::new();
    compound.extend_from_slice(&pli);
    compound.extend_from_slice(&remb);
    let wire_rtcp = client.protect_rtcp(&compound).expect("protect_rtcp");
    let mut plain_rtcp = Vec::new();
    server
        .unprotect_rtcp(&wire_rtcp, &mut plain_rtcp)
        .expect("unprotect_rtcp");
    let events = parse_rtcp_feedback(&plain_rtcp);
    assert_eq!(events.len(), 2);
    assert_eq!(events[0], RtcpFeedbackEvent::KeyframeRequest);
    match events[1] {
        RtcpFeedbackEvent::RembBitrate(bps) => {
            assert!(
                (1_190_000..=1_210_000).contains(&bps),
                "unexpected remb {bps}"
            );
        }
        other => panic!("expected REMB, got {other:?}"),
    }
}

#[test]
fn video_reorderer_recovers_out_of_order_and_emits_nack_and_rr() {
    let mut reorder = VideoRtpReorderer::new();
    let p1 = reorder.push(IncomingVideoRtp {
        codec: VideoRxCodec::H264,
        seq: 10,
        timestamp: 90_000,
        marker: RtpMarker::Clear,
        rotation_deg: 90,
        now_ms: 100,
        payload: &[0x67, 1],
    });
    assert_eq!(p1.len(), 1);
    assert_eq!(p1[0].seq, 10);

    // Packet 12 arrives before 11 -> buffered, NACK emitted for 11.
    let p2 = reorder.push(IncomingVideoRtp {
        codec: VideoRxCodec::H264,
        seq: 12,
        timestamp: 90_000,
        marker: RtpMarker::Set,
        rotation_deg: 90,
        now_ms: 105,
        payload: &[0x65, 3],
    });
    assert!(p2.is_empty());
    let nacks = reorder.take_nacks();
    assert_eq!(nacks, vec![11]);
    let nack_pkt = build_rtcp_nack(1, 2, &nacks);
    assert_eq!(nack_pkt.len(), 16);

    // Retransmitted / reordered packet 11 arrives -> releases 11 then 12 in order.
    let p3 = reorder.push(IncomingVideoRtp {
        codec: VideoRxCodec::H264,
        seq: 11,
        timestamp: 90_000,
        marker: RtpMarker::Clear,
        rotation_deg: 90,
        now_ms: 115,
        payload: &[0x68, 2],
    });
    assert_eq!(p3.iter().map(|p| p.seq).collect::<Vec<_>>(), vec![11, 12]);

    let report = reorder.take_report().expect("rr report");
    assert_eq!(report.fraction_lost, 0);
    assert_eq!(report.extended_highest_seq, 12);
    let rr_pkt = build_rtcp_rr(1, 2, report);
    assert_eq!(rr_pkt[1], 201);
}

#[test]
fn h264_depacketizer_drops_corrupted_p_frames_until_next_idr() {
    let mut dep = H264Depacketizer::new();
    // Clean IDR frame at seq 1.
    let idr = dep
        .push_rtp(1, 1_000, RtpMarker::Set, 90, &[0x65, 0xAA])
        .expect("idr");
    assert!(idr.is_keyframe);
    assert_eq!(idr.rotation_deg, 90);

    // Sequence jump to seq 3 (packet 2 lost) with P-frame -> dropped, awaits keyframe.
    assert!(
        dep.push_rtp(3, 4_000, RtpMarker::Set, 90, &[0x41, 0xBB])
            .is_none()
    );
    assert!(dep.take_needs_keyframe());
    // Subsequent P-frame at seq 4 is also gated until clean IDR arrives.
    assert!(
        dep.push_rtp(4, 7_000, RtpMarker::Set, 90, &[0x41, 0xCC])
            .is_none()
    );

    // Clean IDR at seq 5 unlocks output with updated rotation.
    let recovery = dep
        .push_rtp(5, 10_000, RtpMarker::Set, 270, &[0x65, 0xDD])
        .expect("recovery idr");
    assert!(recovery.is_keyframe);
    assert_eq!(recovery.rotation_deg, 270);
}

#[test]
fn h264_encoder_emits_distinct_sps_for_portrait_and_landscape() {
    let mut enc = BaselineH264Encoder::new();

    let portrait = vec![128u8; 360 * 640 * 4];
    let p_au = enc.encode_rgba(&portrait, 360, 640);
    assert!(p_au.starts_with(&[0, 0, 0, 1, 0x67]));

    let landscape = vec![128u8; 640 * 360 * 4];
    let l_au = enc.encode_rgba(&landscape, 640, 360);
    assert!(l_au.starts_with(&[0, 0, 0, 1, 0x67]));

    // Portrait (192x256) and landscape (256x192) encode different SPS dimensions.
    assert_ne!(&p_au[..20], &l_au[..20]);
}

#[test]
fn negotiate_channels_answer_strips_transport_cc_and_keeps_remb_nack_rtx_cvo() {
    use crangram_voip::tgcalls::{
        CallDirection, FeedbackType, MediaContent, MediaKind, NegotiateChannels, PayloadType,
        RtpExtension, SignalingCrypto, SignalingMessage, SsrcGroup, TgCallsConfig, TgCallsSession,
        decode_signaling_message, encode_signaling_message,
    };

    let call_key = [0x3Cu8; 256];
    let mut session = TgCallsSession::new(TgCallsConfig {
        is_outgoing: false,
        video_enabled: true,
        rx_video_codecs: vec![VideoRxCodec::H264],
        call_key,
        entropy: [0x11u8; 32],
        now_unix_secs: 1_750_000_000,
        now_ms: 1_000,
        ice_servers: Vec::new(),
    })
    .expect("session");

    let mut peer_sig = SignalingCrypto::new(call_key, CallDirection::Outgoing);
    let offer = SignalingMessage::NegotiateChannels(NegotiateChannels {
        exchange_id: 99_999,
        contents: vec![
            MediaContent {
                kind: MediaKind::Audio,
                ssrc: 1001,
                ssrc_groups: Vec::new(),
                payload_types: vec![PayloadType {
                    id: 111,
                    name: "opus".to_owned(),
                    clockrate: 48_000,
                    channels: 2,
                    feedback_types: vec![FeedbackType {
                        kind: "transport-cc".to_owned(),
                        subtype: String::new(),
                    }],
                    parameters: Vec::new(),
                }],
                rtp_extensions: vec![
                    RtpExtension {
                        id: 1,
                        uri: "urn:ietf:params:rtp-hdrext:ssrc-audio-level".to_owned(),
                    },
                    RtpExtension {
                        id: 5,
                        uri: "http://www.ietf.org/id/draft-holmer-rmcat-transport-wide-cc-extensions-01"
                            .to_owned(),
                    },
                ],
            },
            MediaContent {
                kind: MediaKind::Video,
                ssrc: 2002,
                ssrc_groups: vec![SsrcGroup {
                    semantics: "FID".to_owned(),
                    ssrcs: vec![2002, 2003],
                }],
                payload_types: vec![
                    PayloadType {
                        id: 102,
                        name: "H264".to_owned(),
                        clockrate: 90_000,
                        channels: 0,
                        feedback_types: vec![
                            FeedbackType {
                                kind: "transport-cc".to_owned(),
                                subtype: String::new(),
                            },
                            FeedbackType {
                                kind: "goog-remb".to_owned(),
                                subtype: String::new(),
                            },
                            FeedbackType {
                                kind: "nack".to_owned(),
                                subtype: String::new(),
                            },
                            FeedbackType {
                                kind: "nack".to_owned(),
                                subtype: "pli".to_owned(),
                            },
                        ],
                        parameters: Vec::new(),
                    },
                    PayloadType {
                        id: 103,
                        name: "rtx".to_owned(),
                        clockrate: 90_000,
                        channels: 0,
                        feedback_types: Vec::new(),
                        parameters: vec![("apt".to_owned(), "102".to_owned())],
                    },
                ],
                rtp_extensions: vec![
                    RtpExtension {
                        id: 4,
                        uri: "urn:3gpp:video-orientation".to_owned(),
                    },
                    RtpExtension {
                        id: 5,
                        uri: "http://www.ietf.org/id/draft-holmer-rmcat-transport-wide-cc-extensions-01"
                            .to_owned(),
                    },
                ],
            },
        ],
    });
    let wire = peer_sig.encrypt_reliable(&encode_signaling_message(&offer), 1_000);
    session
        .handle_signaling(&wire, 1_010)
        .expect("handle offer");

    let mut found_answer = None;
    for out in session.drain_signaling() {
        for json in peer_sig.decrypt_v2(&out).expect("decrypt") {
            if let Ok(SignalingMessage::NegotiateChannels(neg)) = decode_signaling_message(&json)
                && neg.exchange_id == 99_999
            {
                found_answer = Some(neg);
            }
        }
    }
    let answer = found_answer.expect("answer emitted for incoming exchange_id");
    assert_eq!(answer.contents.len(), 2);
    for content in &answer.contents {
        assert!(
            content
                .rtp_extensions
                .iter()
                .all(|e| !e.uri.contains("transport-wide-cc")),
            "answer must strip transport-wide-cc extension"
        );
        for pt in &content.payload_types {
            assert!(
                pt.feedback_types
                    .iter()
                    .all(|fb| !fb.kind.eq_ignore_ascii_case("transport-cc")),
                "answer must strip transport-cc feedback"
            );
        }
    }
    let video = answer
        .contents
        .iter()
        .find(|c| c.kind == MediaKind::Video)
        .expect("video content");
    assert!(
        video
            .rtp_extensions
            .iter()
            .any(|e| e.uri.contains("video-orientation"))
    );
    assert!(video.payload_types.iter().any(|pt| pt.name == "rtx"));
    assert_eq!(video.ssrc_groups.len(), 1);
}

#[test]
fn a_screen_needs_an_accepted_video_channel_and_signals_screencast_instead_of_camera() {
    use crangram_voip::tgcalls::{
        CallDirection, MediaKind, SignalingCrypto, SignalingMessage, TgCallsConfig, TgCallsSession,
        decode_signaling_message, encode_signaling_message,
    };

    let call_key = [0x39; 256];
    let mut sender = TgCallsSession::new(TgCallsConfig {
        is_outgoing: true,
        video_enabled: true,
        rx_video_codecs: vec![VideoRxCodec::H264],
        call_key,
        entropy: [0x3a; 32],
        now_unix_secs: 1_750_000_000,
        now_ms: 1000,
        ice_servers: Vec::new(),
    })
    .expect("session");
    let mut peer = SignalingCrypto::new(call_key, CallDirection::Incoming);
    sender.start_initial_setup(1000);
    let mut offer = None;
    for wire in sender.drain_signaling() {
        for bytes in peer.decrypt_v2(&wire).expect("initial signals") {
            if let Ok(SignalingMessage::NegotiateChannels(channels)) =
                decode_signaling_message(&bytes)
            {
                offer = Some(channels);
            }
        }
    }
    assert!(!sender.can_send_video());
    let mut offer = offer.expect("video offer");
    let answer = SignalingMessage::NegotiateChannels(offer.clone());
    let wire = peer.encrypt_reliable(&encode_signaling_message(&answer), 1001);
    sender.handle_signaling(&wire, 1001).expect("accepted");
    assert!(sender.can_send_video());

    for (time, screen, expected) in [
        (1002, true, ("inactive", "active")),
        (1003, false, ("inactive", "inactive")),
    ] {
        sender.set_local_screen_active(screen);
        sender.tick(time);
        let mut received = None;
        for wire in sender.drain_signaling() {
            for bytes in peer.decrypt_v2(&wire).expect("outbound signals") {
                if let Ok(SignalingMessage::MediaState(state)) = decode_signaling_message(&bytes) {
                    received = Some(state);
                }
            }
        }
        let state = received.expect("screen state");
        assert_eq!(
            (state.video_state.as_str(), state.screencast_state.as_str()),
            expected
        );
    }
    offer
        .contents
        .retain(|track| track.kind == MediaKind::Audio);
    let decline = SignalingMessage::NegotiateChannels(offer);
    let wire = peer.encrypt_reliable(&encode_signaling_message(&decline), 1004);
    sender.handle_signaling(&wire, 1004).expect("audio only");
    assert!(!sender.can_send_video());
}
