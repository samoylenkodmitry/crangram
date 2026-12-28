//! Offline primary and media links must respect the transport retry deadline.

use core::{
    net::SocketAddr,
    sync::atomic::{AtomicUsize, Ordering},
};
use std::sync::Arc;

use crangram_client::dc_link::{DcLink, DcLinkConfig, LinkPurpose};
use crangram_mtproto::{ConnectionConfig, DcId, Environment};
use cranpose_services::{
    DnsLookupHandle, SocketError, SocketProvider, TcpStreamHandle, UdpSocketHandle,
    clear_platform_sockets, set_platform_sockets,
};

#[derive(Default)]
struct Offline(AtomicUsize);

impl SocketProvider for Offline {
    fn resolve(&self, _: &str, _: u16) -> Result<DnsLookupHandle, SocketError> {
        Err(SocketError::Unsupported)
    }

    fn connect_tcp(&self, _: SocketAddr) -> Result<TcpStreamHandle, SocketError> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Err(SocketError::Closed)
    }

    fn bind_udp(&self, _: SocketAddr) -> Result<UdpSocketHandle, SocketError> {
        Err(SocketError::Unsupported)
    }
}

fn offline_link(purpose: LinkPurpose) -> DcLink {
    DcLink::new(
        DcLinkConfig {
            env: Environment::Test,
            dc_id: DcId(2),
            purpose,
            connection: ConnectionConfig {
                api_id: i32::default(),
                device_model: String::new(),
                system_version: String::new(),
                app_version: String::new(),
                system_lang_code: String::new(),
                lang_code: String::new(),
                lang_pack: String::new(),
            },
        },
        None,
    )
}

#[test]
fn repeated_connection_requests_wait_for_backoff_on_main_and_media_links() {
    let sockets = Arc::new(Offline::default());
    set_platform_sockets(Arc::<Offline>::clone(&sockets));
    for purpose in [LinkPurpose::Main, LinkPurpose::Media] {
        let mut link = offline_link(purpose);
        let before = sockets.0.load(Ordering::Relaxed);
        link.connect_now(0);
        assert_eq!(sockets.0.load(Ordering::Relaxed), before + 1);
        link.connect_now(1);
        link.tick(1);
        assert_eq!(sockets.0.load(Ordering::Relaxed), before + 1);
        let later = u64::MAX / 2;
        link.tick(later);
        link.connect_now(later);
        assert_eq!(sockets.0.load(Ordering::Relaxed), before + 2);
        link.disconnect();
        link.connect_now(later);
        assert_eq!(sockets.0.load(Ordering::Relaxed), before + 3);
    }
    clear_platform_sockets();
}
