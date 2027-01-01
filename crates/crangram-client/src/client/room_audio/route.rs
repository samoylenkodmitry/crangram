//! A separate UDP route per Telegram media connection. A presentation
//! shares the room wake channel, never its socket or transport credentials.
use std::net::SocketAddr;

use coroflow::{Capacity, Receiver, Sender, channel};
use crangram_voip::tgcalls::{GroupAnswer, GroupCallOffer, GroupTransport};
use cranpose_services::{SocketError, UdpSocketHandle, monotonic_nanos, sockets};

pub(super) struct Route {
    socket: UdpSocketHandle,
    failure: Receiver<()>,
    buffer: Vec<u8>,
}

impl Route {
    pub(super) fn open(
        offer: GroupCallOffer,
        answer: GroupAnswer,
        wake: &Sender<()>,
    ) -> Result<(Self, GroupTransport), String> {
        let provider = sockets();
        let mut socket = answer
            .candidates
            .iter()
            .find_map(|candidate| provider.bind_routed_udp(candidate.address).ok())
            .ok_or("No route to the room media server")?;
        let local = socket.local_addr().ok_or("No local media address")?;
        let (failed, failure) = channel(Capacity::Conflated);
        let incoming = wake.clone();
        socket
            .on_readable(move |result| {
                if result.is_err() {
                    let _ = failed.try_send(());
                }
                let _ = incoming.try_send(());
            })
            .map_err(|e| e.to_string())?;
        let transport = GroupTransport::new(offer, answer, local, monotonic_nanos())
            .map_err(|e| e.to_string())?;
        Ok((
            Self {
                socket,
                failure,
                buffer: vec![0; u16::MAX as usize],
            },
            transport,
        ))
    }

    pub(super) fn read(&mut self) -> Result<Option<(SocketAddr, &[u8])>, String> {
        if self.failure.try_recv().is_ok() {
            return Err("The media socket closed".into());
        }
        match self.socket.try_recv_from(&mut self.buffer) {
            Ok((size, address)) => Ok(Some((address, &self.buffer[..size]))),
            Err(SocketError::WouldBlock) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    // Drop late media instead of queueing it across a network stall.
    pub(super) fn flush(&mut self, transport: &mut GroupTransport) -> Result<bool, String> {
        let mut complete = true;
        for (remote, packet) in transport.outgoing() {
            match self.socket.try_send_to(&packet, remote) {
                Ok(n) => complete &= n == packet.len(),
                Err(SocketError::WouldBlock) => complete = false,
                Err(error) => return Err(error.to_string()),
            }
        }
        Ok(complete)
    }
}
