use std::net::{IpAddr, SocketAddr};

use crangram_tl::api::enums;
use crangram_voip::tgcalls::{GroupAnswer, GroupCandidate};
use serde_json::Value;

pub(in crate::client) fn parameters(updates: &enums::Updates) -> Option<&str> {
    let items = match updates {
        enums::Updates::Updates(u) => u.updates.as_slice(),
        enums::Updates::Combined(u) => u.updates.as_slice(),
        enums::Updates::UpdateShort(u) => std::slice::from_ref(&u.update),
        _ => return None,
    };
    items.iter().rev().find_map(|item| match item {
        enums::Update::GroupCallConnection(connection) if !connection.presentation => {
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
fn camera_payload(video: &Value) -> Option<u8> {
    let codecs = video["payload-types"].as_array()?;
    codecs.iter().find_map(|codec| {
        let pt = u8::try_from(number(&codec["id"])?).ok()?;
        let valid = (96..=127).contains(&pt)
            && pt != crangram_voip::tgcalls::OPUS_PAYLOAD_TYPE
            && codec["name"].as_str()?.eq_ignore_ascii_case("h264")
            && number(&codec["clockrate"])? == crangram_voip::tgcalls::H264_CLOCK_RATE
            && number(&codec["parameters"]["packetization-mode"])? == 1
            && codecs
                .iter()
                .filter(|c| number(&c["id"]) == Some(u32::from(pt)))
                .count()
                == 1;
        valid.then_some(pt)
    })
}

pub(in crate::client) fn parse(updates: &enums::Updates) -> Option<GroupAnswer> {
    let mut value: Value = serde_json::from_str(parameters(updates)?).ok()?;
    let camera_payload = camera_payload(&value["video"]);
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
        camera_payload,
        ufrag,
        password,
        fingerprints,
        candidates,
    })
}
