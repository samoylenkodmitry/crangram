use super::parse_rtp;
use crate::tgcalls::h264_enc::BaselineH264Encoder;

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
