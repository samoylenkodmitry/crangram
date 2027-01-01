use std::net::{IpAddr, SocketAddr};

use crangram_tl::api::enums;
use crangram_voip::tgcalls::{
    GroupAnswer, GroupCandidate, GroupRtx, GroupVideoFormats, GroupVideoPayload, H264_CLOCK_RATE,
    OPUS_PAYLOAD_TYPE, VideoRxCodec,
};
use serde_json::Value;

pub(in crate::client) fn parameters(updates: &enums::Updates) -> Option<&str> {
    connection(updates, false)
}

fn connection(updates: &enums::Updates, presentation: bool) -> Option<&str> {
    let items = match updates {
        enums::Updates::Updates(u) => u.updates.as_slice(),
        enums::Updates::Combined(u) => u.updates.as_slice(),
        enums::Updates::UpdateShort(u) => std::slice::from_ref(&u.update),
        _ => return None,
    };
    items.iter().rev().find_map(|item| match item {
        enums::Update::GroupCallConnection(connection)
            if connection.presentation == presentation =>
        {
            Some(connection.params.data.as_str())
        }
        _ => None,
    })
}

fn number(value: &Value) -> Option<u32> {
    value
        .as_str()
        .and_then(|s| s.parse().ok())
        .or_else(|| value.as_u64()?.try_into().ok())
}

fn candidate(item: &Value) -> Option<GroupCandidate> {
    if !item["protocol"].as_str()?.eq_ignore_ascii_case("udp") || number(&item["component"])? != 1 {
        return None;
    }
    let ip: IpAddr = item["ip"].as_str()?.parse().ok()?;
    let port = u16::try_from(number(&item["port"])?).ok()?;
    if port == 0 || ip.is_unspecified() || ip.is_multicast() || ip.is_loopback() {
        return None;
    }
    Some(GroupCandidate {
        address: SocketAddr::new(ip, port),
        priority: number(&item["priority"])?,
        foundation: item["foundation"].as_str()?.to_owned(),
        kind: item["type"].as_str()?.to_owned(),
    })
}

// The SFU chooses the dynamic payload ID. FU-A fragmentation needs RFC 6184
// non-interleaved mode. An absent or incompatible offer leaves audio available.
fn payload(codecs: &[Value], codec: &Value, name: &str) -> Option<u8> {
    let pt = u8::try_from(number(&codec["id"])?).ok()?;
    let valid = (96..=127).contains(&pt)
        && pt != OPUS_PAYLOAD_TYPE
        && codec["name"].as_str()?.eq_ignore_ascii_case(name)
        && number(&codec["clockrate"])? == H264_CLOCK_RATE
        && codecs
            .iter()
            .filter(|c| number(&c["id"]) == Some(u32::from(pt)))
            .count()
            == 1;
    valid.then_some(pt)
}

fn retransmission(codecs: &[Value], primary: &Value, pt: u8) -> Option<GroupRtx> {
    if !primary["rtcp-fbs"]
        .as_array()?
        .iter()
        .any(|fb| fb["type"] == "nack" && fb["subtype"].as_str().is_none_or(str::is_empty))
    {
        return None;
    }
    let mut matches = codecs.iter().filter_map(|codec| {
        let payload_type = payload(codecs, codec, "rtx")?;
        let params = &codec["parameters"];
        if number(&params["apt"])? != u32::from(pt) {
            return None;
        }
        let retention_ms = match params.get("rtx-time") {
            None => None,
            Some(value) => Some(number(value)?),
        };
        Some(GroupRtx {
            payload_type,
            retention_ms,
        })
    });
    let format = matches.next()?;
    matches.next().is_none().then_some(format)
}

fn video_formats(video: &Value) -> GroupVideoFormats {
    let Some(codecs) = video["payload-types"].as_array() else {
        return GroupVideoFormats::default();
    };
    let payloads = codecs
        .iter()
        .filter_map(|codec| {
            let (primary, format) = if let Some(id) = payload(codecs, codec, "vp8") {
                (id, VideoRxCodec::Vp8)
            } else {
                let primary = payload(codecs, codec, "h264")?;
                if number(&codec["parameters"]["packetization-mode"])? != 1 {
                    return None;
                }
                (primary, VideoRxCodec::H264)
            };
            Some(GroupVideoPayload {
                codec: format,
                primary,
                repair: retransmission(codecs, codec, primary),
            })
        })
        .collect();
    let orientation = video["rtp-hdrexts"].as_array().and_then(|extensions| {
        extensions.iter().find_map(|ext| {
            let id = u8::try_from(number(&ext["id"])?).ok()?;
            (id != 0 && ext["uri"] == "urn:3gpp:video-orientation").then_some(id)
        })
    });
    GroupVideoFormats {
        payloads,
        orientation,
    }
}

pub(in crate::client) fn parse(updates: &enums::Updates) -> Option<GroupAnswer> {
    decode(parameters(updates)?)
}

pub(super) fn presentation(updates: &enums::Updates) -> Option<GroupAnswer> {
    decode(connection(updates, true)?)
}

fn decode(params: &str) -> Option<GroupAnswer> {
    let mut value: Value = serde_json::from_str(params).ok()?;
    if value["stream"].as_bool() == Some(true) || value["rtmp"].as_bool() == Some(true) {
        return None;
    }
    let video_formats = video_formats(&value["video"]);
    let transport = value.get_mut("transport")?;
    let fingerprints = transport["fingerprints"]
        .as_array()?
        .iter()
        .filter_map(|fp| {
            if !fp["hash"].as_str()?.eq_ignore_ascii_case("sha-256") {
                return None;
            }
            Some(fp["fingerprint"].as_str()?.to_owned())
        })
        .collect::<Vec<_>>();
    let mut candidates = transport["candidates"]
        .as_array()?
        .iter()
        .filter_map(candidate)
        .collect::<Vec<_>>();
    candidates.sort_by_key(|c| std::cmp::Reverse(c.priority));
    if candidates.is_empty() || fingerprints.is_empty() {
        return None;
    }
    let ufrag = transport["ufrag"].as_str()?.to_owned();
    let Value::String(password) = transport["pwd"].take() else {
        return None;
    };
    Some(GroupAnswer {
        video_formats,
        ufrag,
        password,
        fingerprints,
        candidates,
    })
}
