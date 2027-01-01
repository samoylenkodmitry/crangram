use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use crangram_crypto::{md5, sha256};
use hmac::{Hmac, Mac};
use sha1::Sha1;

const STUN_MAGIC: [u8; 4] = [0x21, 0x12, 0xA4, 0x42];

const MSG_ALLOCATE_REQUEST: u16 = 0x0003;
const MSG_ALLOCATE_SUCCESS: u16 = 0x0103;
const MSG_ALLOCATE_ERROR: u16 = 0x0113;
const MSG_REFRESH_REQUEST: u16 = 0x0004;
const MSG_CREATE_PERM_REQUEST: u16 = 0x0008;
const MSG_CREATE_PERM_SUCCESS: u16 = 0x0108;
const MSG_CREATE_PERM_ERROR: u16 = 0x0118;
const MSG_SEND_INDICATION: u16 = 0x0016;
const MSG_DATA_INDICATION: u16 = 0x0017;

const ATTR_MAPPED_ADDRESS: u16 = 0x0001;
const ATTR_USERNAME: u16 = 0x0006;
const ATTR_MESSAGE_INTEGRITY: u16 = 0x0008;
const ATTR_ERROR_CODE: u16 = 0x0009;
const ATTR_XOR_PEER_ADDRESS: u16 = 0x0012;
const ATTR_DATA: u16 = 0x0013;
const ATTR_REALM: u16 = 0x0014;
const ATTR_NONCE: u16 = 0x0015;
const ATTR_XOR_RELAYED_ADDRESS: u16 = 0x0016;
const ATTR_REQUESTED_TRANSPORT: u16 = 0x0019;
const ATTR_XOR_MAPPED_ADDRESS: u16 = 0x0020;
const ATTR_SOFTWARE: u16 = 0x8022;

const TELEGRAM_SOFTWARE: &[u8] = b"Telegram ";
const REQUESTED_UDP: [u8; 4] = [17, 0, 0, 0];
const MAX_ALLOC_ATTEMPTS: u8 = 6;
const ALLOC_RETRY_MS: u64 = 1_500;
const ALLOC_REFRESH_MS: u64 = 240_000;
const PERM_REFRESH_MS: u64 = 210_000;

pub(super) enum TurnEvent {
    Allocated {
        server_addr: SocketAddr,
        relayed_addr: SocketAddr,
        mapped_addr: Option<SocketAddr>,
    },
    DataIndication {
        relayed_addr: SocketAddr,
        peer_addr: SocketAddr,
        data: Vec<u8>,
    },
}

struct PeerPermission {
    ip: IpAddr,
    last_requested_ms: u64,
    granted: bool,
}

pub(super) struct TurnClient {
    server_addr: SocketAddr,
    username: String,
    password: String,
    realm: Option<String>,
    nonce: Option<String>,
    key: Option<[u8; 16]>,
    relayed_addr: Option<SocketAddr>,
    last_alloc_tx_ms: u64,
    last_refresh_ms: u64,
    alloc_attempts: u8,
    permissions: Vec<PeerPermission>,
    entropy: [u8; 32],
    tx_counter: u32,
}

impl TurnClient {
    pub(super) fn new(
        server_addr: SocketAddr,
        username: String,
        password: String,
        entropy: [u8; 32],
    ) -> Self {
        Self {
            server_addr,
            username,
            password,
            realm: None,
            nonce: None,
            key: None,
            relayed_addr: None,
            last_alloc_tx_ms: 0,
            last_refresh_ms: 0,
            alloc_attempts: 0,
            permissions: Vec::new(),
            entropy,
            tx_counter: 0,
        }
    }

    pub(super) const fn server_addr(&self) -> SocketAddr {
        self.server_addr
    }

    pub(super) const fn relayed_addr(&self) -> Option<SocketAddr> {
        self.relayed_addr
    }

    pub(super) fn start_allocate(&mut self, now_ms: u64, out_udp: &mut Vec<(SocketAddr, Vec<u8>)>) {
        if self.relayed_addr.is_some() || self.alloc_attempts >= MAX_ALLOC_ATTEMPTS {
            return;
        }
        self.alloc_attempts = self.alloc_attempts.saturating_add(1);
        self.last_alloc_tx_ms = now_ms;
        let pkt = self.build_allocate_request();
        out_udp.push((self.server_addr, pkt));
    }

    pub(super) fn deadline_ms(&self) -> Option<u64> {
        if self.relayed_addr.is_none() {
            return (self.alloc_attempts < MAX_ALLOC_ATTEMPTS)
                .then(|| self.last_alloc_tx_ms.saturating_add(ALLOC_RETRY_MS));
        }
        let refresh = self.last_refresh_ms.saturating_add(ALLOC_REFRESH_MS);
        self.permissions
            .iter()
            .map(|perm| {
                perm.last_requested_ms.saturating_add(if perm.granted {
                    PERM_REFRESH_MS
                } else {
                    ALLOC_RETRY_MS
                })
            })
            .chain([refresh])
            .min()
    }

    pub(super) fn tick(&mut self, now_ms: u64, out_udp: &mut Vec<(SocketAddr, Vec<u8>)>) {
        if self.relayed_addr.is_none() {
            if self.alloc_attempts < MAX_ALLOC_ATTEMPTS
                && now_ms.saturating_sub(self.last_alloc_tx_ms) >= ALLOC_RETRY_MS
            {
                self.start_allocate(now_ms, out_udp);
            }
            return;
        }
        if now_ms.saturating_sub(self.last_refresh_ms) >= ALLOC_REFRESH_MS {
            self.last_refresh_ms = now_ms;
            if let Some(pkt) = self.build_refresh_request() {
                out_udp.push((self.server_addr, pkt));
            }
        }
        let mut to_request = Vec::new();
        for perm in &mut self.permissions {
            let stale = if perm.granted {
                now_ms.saturating_sub(perm.last_requested_ms) >= PERM_REFRESH_MS
            } else {
                now_ms.saturating_sub(perm.last_requested_ms) >= ALLOC_RETRY_MS
            };
            if stale {
                perm.last_requested_ms = now_ms;
                to_request.push(perm.ip);
            }
        }
        for ip in to_request {
            if let Some(pkt) = self.build_create_permission(ip) {
                out_udp.push((self.server_addr, pkt));
            }
        }
    }

    pub(super) fn ensure_permission(
        &mut self,
        peer_ip: IpAddr,
        now_ms: u64,
        out_udp: &mut Vec<(SocketAddr, Vec<u8>)>,
    ) {
        if peer_ip.is_ipv4() != self.server_addr.is_ipv4() {
            return;
        }
        if self.permissions.iter().any(|p| p.ip == peer_ip) {
            return;
        }
        self.permissions.push(PeerPermission {
            ip: peer_ip,
            last_requested_ms: now_ms,
            granted: false,
        });
        if self.relayed_addr.is_some()
            && let Some(pkt) = self.build_create_permission(peer_ip)
        {
            out_udp.push((self.server_addr, pkt));
        }
    }

    pub(super) fn wrap_send_indication(
        &mut self,
        peer_addr: SocketAddr,
        payload: &[u8],
        now_ms: u64,
        out_udp: &mut Vec<(SocketAddr, Vec<u8>)>,
    ) {
        self.ensure_permission(peer_addr.ip(), now_ms, out_udp);
        let tid = self.next_trans_id();
        let mut attrs = Vec::with_capacity(payload.len() + 40);
        push_xor_addr_attr(&mut attrs, ATTR_XOR_PEER_ADDRESS, peer_addr, &tid);
        push_attr(&mut attrs, ATTR_DATA, payload);
        out_udp.push((
            self.server_addr,
            finish_stun_packet(MSG_SEND_INDICATION, &tid, &attrs, None),
        ));
    }

    pub(super) fn handle_udp(
        &mut self,
        from: SocketAddr,
        data: &[u8],
        now_ms: u64,
        out_udp: &mut Vec<(SocketAddr, Vec<u8>)>,
    ) -> Option<TurnEvent> {
        if from != self.server_addr || data.len() < 20 || data[4..8] != STUN_MAGIC {
            return None;
        }
        let msg_type = u16::from_be_bytes([data[0], data[1]]);
        let msg_len = usize::from(u16::from_be_bytes([data[2], data[3]]));
        let end = 20usize.checked_add(msg_len)?.min(data.len());
        let tid = &data[8..20];

        match msg_type {
            MSG_ALLOCATE_ERROR => {
                let (code, realm, nonce) = parse_error_attrs(&data[20..end]);
                if matches!(code, Some(401 | 438))
                    && let (Some(r), Some(n)) = (realm, nonce)
                {
                    let key_input = format!("{}:{r}:{}", self.username, self.password);
                    self.key = Some(md5(key_input.as_bytes()));
                    self.realm = Some(r);
                    self.nonce = Some(n);
                    self.last_alloc_tx_ms = now_ms;
                    let pkt = self.build_allocate_request();
                    out_udp.push((self.server_addr, pkt));
                }
                None
            }
            MSG_ALLOCATE_SUCCESS => {
                let (relayed, mapped) = parse_allocate_addrs(&data[20..end], tid);
                let relayed_addr = relayed?;
                let is_new = self.relayed_addr != Some(relayed_addr);
                self.relayed_addr = Some(relayed_addr);
                self.last_refresh_ms = now_ms;
                let ips: Vec<IpAddr> = self.permissions.iter().map(|p| p.ip).collect();
                for ip in ips {
                    if let Some(pkt) = self.build_create_permission(ip) {
                        out_udp.push((self.server_addr, pkt));
                    }
                }
                is_new.then_some(TurnEvent::Allocated {
                    server_addr: self.server_addr,
                    relayed_addr,
                    mapped_addr: mapped,
                })
            }
            MSG_CREATE_PERM_SUCCESS => {
                for perm in &mut self.permissions {
                    perm.granted = true;
                }
                None
            }
            MSG_CREATE_PERM_ERROR => {
                let (code, realm, nonce) = parse_error_attrs(&data[20..end]);
                if code == Some(438)
                    && let (Some(r), Some(n)) = (realm, nonce)
                {
                    let key_input = format!("{}:{r}:{}", self.username, self.password);
                    self.key = Some(md5(key_input.as_bytes()));
                    self.realm = Some(r);
                    self.nonce = Some(n);
                }
                None
            }
            MSG_DATA_INDICATION => {
                let relayed_addr = self.relayed_addr?;
                let (peer_addr, inner) = parse_data_indication(&data[20..end], tid)?;
                Some(TurnEvent::DataIndication {
                    relayed_addr,
                    peer_addr,
                    data: inner,
                })
            }
            _ => None,
        }
    }

    fn build_allocate_request(&mut self) -> Vec<u8> {
        let tid = self.next_trans_id();
        let mut attrs = Vec::with_capacity(160);
        push_attr(&mut attrs, ATTR_REQUESTED_TRANSPORT, &REQUESTED_UDP);
        push_attr(&mut attrs, ATTR_SOFTWARE, TELEGRAM_SOFTWARE);
        let key = self.push_auth_attrs(&mut attrs);
        finish_stun_packet(MSG_ALLOCATE_REQUEST, &tid, &attrs, key.as_ref())
    }

    fn build_refresh_request(&mut self) -> Option<Vec<u8>> {
        let tid = self.next_trans_id();
        let mut attrs = Vec::with_capacity(128);
        push_attr(&mut attrs, ATTR_SOFTWARE, TELEGRAM_SOFTWARE);
        let key = self.push_auth_attrs(&mut attrs)?;
        Some(finish_stun_packet(
            MSG_REFRESH_REQUEST,
            &tid,
            &attrs,
            Some(&key),
        ))
    }

    fn build_create_permission(&mut self, peer_ip: IpAddr) -> Option<Vec<u8>> {
        let tid = self.next_trans_id();
        let mut attrs = Vec::with_capacity(144);
        push_xor_addr_attr(
            &mut attrs,
            ATTR_XOR_PEER_ADDRESS,
            SocketAddr::new(peer_ip, 0),
            &tid,
        );
        push_attr(&mut attrs, ATTR_SOFTWARE, TELEGRAM_SOFTWARE);
        let key = self.push_auth_attrs(&mut attrs)?;
        Some(finish_stun_packet(
            MSG_CREATE_PERM_REQUEST,
            &tid,
            &attrs,
            Some(&key),
        ))
    }

    fn push_auth_attrs(&self, attrs: &mut Vec<u8>) -> Option<[u8; 16]> {
        let key = self.key?;
        let realm = self.realm.as_deref()?;
        let nonce = self.nonce.as_deref()?;
        push_attr(attrs, ATTR_USERNAME, self.username.as_bytes());
        push_attr(attrs, ATTR_REALM, realm.as_bytes());
        push_attr(attrs, ATTR_NONCE, nonce.as_bytes());
        Some(key)
    }

    fn next_trans_id(&mut self) -> [u8; 12] {
        let mut input = [0u8; 32 + 18 + 4];
        input[..32].copy_from_slice(&self.entropy);
        input[32..50].copy_from_slice(b"crangram-turn-tid!");
        input[50..54].copy_from_slice(&self.tx_counter.to_le_bytes());
        self.tx_counter = self.tx_counter.wrapping_add(1);
        let digest = sha256(&input);
        let mut id = [0u8; 12];
        id.copy_from_slice(&digest[..12]);
        id
    }
}

fn push_attr(out: &mut Vec<u8>, attr_type: u16, value: &[u8]) {
    out.extend_from_slice(&attr_type.to_be_bytes());
    out.extend_from_slice(&(value.len() as u16).to_be_bytes());
    out.extend_from_slice(value);
    let pad = (4 - (value.len() % 4)) % 4;
    out.resize(out.len() + pad, 0);
}

fn push_xor_addr_attr(out: &mut Vec<u8>, attr_type: u16, addr: SocketAddr, tid: &[u8; 12]) {
    let xport = addr.port() ^ u16::from_be_bytes([STUN_MAGIC[0], STUN_MAGIC[1]]);
    match addr.ip() {
        IpAddr::V4(ip) => {
            let oct = ip.octets();
            let val = [
                0x00,
                0x01,
                (xport >> 8) as u8,
                (xport & 0xFF) as u8,
                oct[0] ^ STUN_MAGIC[0],
                oct[1] ^ STUN_MAGIC[1],
                oct[2] ^ STUN_MAGIC[2],
                oct[3] ^ STUN_MAGIC[3],
            ];
            push_attr(out, attr_type, &val);
        }
        IpAddr::V6(ip) => {
            let oct = ip.octets();
            let mut val = [0u8; 20];
            val[1] = 0x02;
            val[2..4].copy_from_slice(&xport.to_be_bytes());
            for idx in 0..4 {
                val[4 + idx] = oct[idx] ^ STUN_MAGIC[idx];
            }
            for idx in 0..12 {
                val[8 + idx] = oct[4 + idx] ^ tid[idx];
            }
            push_attr(out, attr_type, &val);
        }
    }
}

fn finish_stun_packet(
    msg_type: u16,
    tid: &[u8; 12],
    attrs: &[u8],
    integrity_key: Option<&[u8; 16]>,
) -> Vec<u8> {
    let extra = if integrity_key.is_some() { 24 } else { 0 };
    let mut pkt = Vec::with_capacity(20 + attrs.len() + extra);
    pkt.extend_from_slice(&msg_type.to_be_bytes());
    pkt.extend_from_slice(&((attrs.len() + extra) as u16).to_be_bytes());
    pkt.extend_from_slice(&STUN_MAGIC);
    pkt.extend_from_slice(tid);
    pkt.extend_from_slice(attrs);
    if let Some(key) = integrity_key
        && let Ok(mut mac) = <Hmac<Sha1> as Mac>::new_from_slice(key)
    {
        mac.update(&pkt);
        let tag = mac.finalize().into_bytes();
        push_attr(&mut pkt, ATTR_MESSAGE_INTEGRITY, &tag);
    }
    pkt
}

fn parse_error_attrs(attrs: &[u8]) -> (Option<u16>, Option<String>, Option<String>) {
    let mut code = None;
    let mut realm = None;
    let mut nonce = None;
    for (kind, val) in StunAttrIter::new(attrs) {
        match kind {
            ATTR_ERROR_CODE if val.len() >= 4 => {
                let class = u16::from(val[2] & 0x07);
                let num = u16::from(val[3]);
                code = Some(class * 100 + num);
            }
            ATTR_REALM => {
                if let Ok(s) = core::str::from_utf8(val) {
                    realm = Some(s.to_owned());
                }
            }
            ATTR_NONCE => {
                if let Ok(s) = core::str::from_utf8(val) {
                    nonce = Some(s.to_owned());
                }
            }
            _ => {}
        }
    }
    (code, realm, nonce)
}

fn parse_allocate_addrs(attrs: &[u8], tid: &[u8]) -> (Option<SocketAddr>, Option<SocketAddr>) {
    let mut relayed = None;
    let mut mapped = None;
    for (kind, val) in StunAttrIter::new(attrs) {
        match kind {
            ATTR_XOR_RELAYED_ADDRESS => relayed = decode_xor_addr(val, tid),
            ATTR_XOR_MAPPED_ADDRESS => mapped = decode_xor_addr(val, tid),
            ATTR_MAPPED_ADDRESS if mapped.is_none() => mapped = decode_plain_addr(val),
            _ => {}
        }
    }
    (relayed, mapped)
}

fn parse_data_indication(attrs: &[u8], tid: &[u8]) -> Option<(SocketAddr, Vec<u8>)> {
    let mut peer = None;
    let mut data = None;
    for (kind, val) in StunAttrIter::new(attrs) {
        match kind {
            ATTR_XOR_PEER_ADDRESS => peer = decode_xor_addr(val, tid),
            ATTR_DATA => data = Some(val.to_vec()),
            _ => {}
        }
    }
    Some((peer?, data?))
}

pub(super) fn decode_xor_addr(val: &[u8], trans_id: &[u8]) -> Option<SocketAddr> {
    if val.len() < 8 {
        return None;
    }
    let port = u16::from_be_bytes([val[2] ^ STUN_MAGIC[0], val[3] ^ STUN_MAGIC[1]]);
    match val[1] {
        0x01 => {
            let ip = Ipv4Addr::new(
                val[4] ^ STUN_MAGIC[0],
                val[5] ^ STUN_MAGIC[1],
                val[6] ^ STUN_MAGIC[2],
                val[7] ^ STUN_MAGIC[3],
            );
            Some(SocketAddr::new(IpAddr::V4(ip), port))
        }
        0x02 if val.len() >= 20 && trans_id.len() >= 12 => {
            let mut octets = [0u8; 16];
            for (idx, dst) in octets[..4].iter_mut().enumerate() {
                *dst = val[4 + idx] ^ STUN_MAGIC[idx];
            }
            for (idx, dst) in octets[4..16].iter_mut().enumerate() {
                *dst = val[8 + idx] ^ trans_id[idx];
            }
            Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(octets)), port))
        }
        _ => None,
    }
}

pub(super) fn decode_plain_addr(val: &[u8]) -> Option<SocketAddr> {
    if val.len() < 8 {
        return None;
    }
    let port = u16::from_be_bytes([val[2], val[3]]);
    match val[1] {
        0x01 => Some(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(val[4], val[5], val[6], val[7])),
            port,
        )),
        0x02 if val.len() >= 20 => {
            let octets: [u8; 16] = val[4..20].try_into().ok()?;
            Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(octets)), port))
        }
        _ => None,
    }
}

struct StunAttrIter<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> StunAttrIter<'a> {
    const fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }
}

impl<'a> Iterator for StunAttrIter<'a> {
    type Item = (u16, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        if self.pos + 4 > self.buf.len() {
            return None;
        }
        let kind = u16::from_be_bytes([self.buf[self.pos], self.buf[self.pos + 1]]);
        let len = usize::from(u16::from_be_bytes([
            self.buf[self.pos + 2],
            self.buf[self.pos + 3],
        ]));
        self.pos += 4;
        if self.pos + len > self.buf.len() {
            self.pos = self.buf.len();
            return None;
        }
        let val = &self.buf[self.pos..self.pos + len];
        self.pos += (len + 3) & !3;
        Some((kind, val))
    }
}
