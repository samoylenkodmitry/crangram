//! Telegram's ordered WebRTC data channel over the existing verified DTLS peer.
//! https://github.com/TelegramMessenger/tgcalls/blob/development/tgcalls/SctpDataChannelProviderInterfaceImpl.cpp
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex, OnceLock},
    time::Instant,
};

use bytes::Bytes;
use dimpl::Dtls;
use rand::{Rng, SeedableRng, rngs::StdRng};
use sctp_proto::{
    Association, AssociationHandle, ClientConfig, DatagramEvent, Endpoint, EndpointConfig, Event,
    Payload, PayloadProtocolIdentifier as Ppi, StreamEvent, TransportConfig,
};
use zeroize::Zeroizing;

// Telegram opens reliable ordered stream zero with label "data". Both SCTP
// ports are the WebRTC default (5000). RFC 8832 uses network byte order.
const STREAM: u16 = 0;
const MAX_MESSAGE: u32 = 262_144;
const DCEP_ACK: u8 = 0x02;
fn open_message() -> Vec<u8> {
    let label = b"data";
    let mut bytes = vec![0x03, 0x00];
    bytes.extend_from_slice(&256_u16.to_be_bytes()); // WebRTC low priority.
    bytes.extend_from_slice(&0_u32.to_be_bytes()); // Reliable.
    bytes.extend_from_slice(&(label.len() as u16).to_be_bytes());
    bytes.extend_from_slice(&0_u16.to_be_bytes()); // No subprotocol.
    bytes.extend_from_slice(label);
    bytes
}

// sctp-proto takes a process-wide infallible function pointer. Install it only
// after the caller acquired a complete seed from the platform entropy service.
fn install_random(seed: &[u8; 32]) -> bool {
    static RNG: OnceLock<Mutex<StdRng>> = OnceLock::new();
    static INSTALLED: OnceLock<bool> = OnceLock::new();
    RNG.get_or_init(|| Mutex::new(StdRng::from_seed(*seed)));
    *INSTALLED.get_or_init(|| {
        sctp_proto::set_fill(|bytes| {
            if let Some(rng) = RNG.get() {
                rng.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .fill_bytes(bytes);
            }
        })
    })
}

#[derive(Default)]
pub(super) enum Control {
    #[default]
    Idle,
    Active(Box<Channel>),
    Failed,
}

pub(super) struct Channel {
    peer: SocketAddr,
    endpoint: Endpoint,
    handle: AssociationHandle,
    association: Association,
    opened: bool,
    next: Option<String>,
}

impl Control {
    pub(super) fn queue(
        &mut self,
        peer: SocketAddr,
        now: Instant,
        message: String,
        seed: Option<Zeroizing<[u8; 32]>>,
    ) {
        if matches!(self, Self::Idle | Self::Failed) {
            let Some(seed) = seed else {
                return;
            };
            if !install_random(&seed) {
                *self = Self::Failed;
                return;
            }
            let mut endpoint = Endpoint::new(Arc::new(EndpointConfig::default()), None);
            let mut config = ClientConfig::default();
            config.transport = Arc::new(
                TransportConfig::default()
                    .with_max_send_message_size(MAX_MESSAGE)
                    .with_max_receive_message_size(MAX_MESSAGE),
            );
            let Ok((handle, association)) = endpoint.connect(now, config, peer) else {
                *self = Self::Failed;
                return;
            };
            *self = Self::Active(Box::new(Channel {
                peer,
                endpoint,
                handle,
                association,
                opened: false,
                next: None,
            }));
        }
        if let Self::Active(channel) = self {
            // A selection made during the handshake replaces the older choice.
            channel.next = Some(message);
        }
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        if let Self::Active(channel) = self {
            channel.association.poll_timeout()
        } else {
            None
        }
    }

    pub(super) fn input(&mut self, now: Instant, data: &[u8]) {
        let Self::Active(channel) = self else {
            return;
        };
        if let Some((handle, DatagramEvent::AssociationEvent(event))) =
            channel
                .endpoint
                .handle(now, channel.peer, None, None, Bytes::copy_from_slice(data))
            && handle == channel.handle
        {
            channel.association.handle_event(event);
        }
    }

    // Drain only work made ready by a DTLS record, a new selection or an
    // association deadline. A closed data channel must leave voice intact.
    pub(super) fn flush(&mut self, now: Instant, dtls: &mut Dtls) -> bool {
        let Self::Active(channel) = self else {
            return false;
        };
        if let Some(sent) = channel.flush(now, dtls) {
            return sent;
        }
        *self = Self::Failed;
        false
    }
}

impl Channel {
    fn read(&mut self, id: u16) -> Option<()> {
        let mut stream = self.association.stream(id).ok()?;
        while let Some(message) = stream.read_sctp().ok()? {
            if id == STREAM && message.ppi == Ppi::Dcep {
                let mut ack = [0];
                if message.len() != 1 || message.read(&mut ack).ok()? != 1 || ack != [DCEP_ACK] {
                    return None;
                }
                self.opened = true;
            }
        }
        Some(())
    }

    fn flush(&mut self, now: Instant, dtls: &mut Dtls) -> Option<bool> {
        if self
            .association
            .poll_timeout()
            .is_some_and(|when| when <= now)
        {
            self.association.handle_timeout(now);
        }
        while let Some(event) = self.association.poll() {
            match event {
                Event::Connected => {
                    let mut stream = self.association.open_stream(STREAM, Ppi::String).ok()?;
                    let open = open_message();
                    if stream.write_with_ppi(&open, Ppi::Dcep).ok()? != open.len() {
                        return None;
                    }
                }
                Event::Stream(StreamEvent::Readable { id }) => self.read(id)?,
                Event::AssociationLost { .. }
                | Event::HandshakeFailed { .. }
                | Event::Stream(
                    StreamEvent::Finished { id: STREAM } | StreamEvent::Stopped { id: STREAM, .. },
                ) => return None,
                _ => {}
            }
        }
        while let Some(event) = self.association.poll_endpoint_event() {
            if let Some(event) = self.endpoint.handle_event(self.handle, event) {
                self.association.handle_event(event);
            }
        }
        if self.opened
            && let Some(message) = self.next.take()
        {
            let mut stream = self.association.stream(STREAM).ok()?;
            if stream
                .write_with_ppi(message.as_bytes(), Ppi::String)
                .ok()?
                != message.len()
            {
                return None;
            }
        }
        let mut sent = false;
        while let Some(tx) = self
            .endpoint
            .poll_transmit()
            .or_else(|| self.association.poll_transmit(now))
        {
            if let Payload::RawEncode(packets) = tx.payload {
                for bytes in packets {
                    if dtls.send_application_data(&bytes).ok()? != bytes.len() {
                        return None;
                    }
                    sent = true;
                }
            }
        }
        Some(sent)
    }
}
