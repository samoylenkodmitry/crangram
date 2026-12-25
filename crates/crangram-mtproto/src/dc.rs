//! Telegram data center identifiers, environments, and official endpoints.

use core::{
    fmt,
    net::{Ipv4Addr, Ipv6Addr},
};

/// Offset added to a bare data center ID to identify Telegram's test environment.
pub const TEST_DC_OFFSET: i16 = 10_000;

/// Default MTProto TCP port used by Telegram data centers.
pub const DEFAULT_DC_PORT: u16 = 443;

/// Telegram server environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Environment {
    /// Production Telegram servers.
    Production,
    /// Telegram test environment servers.
    Test,
}

/// Telegram data center identifier (positive for primary DCs; offset by [`TEST_DC_OFFSET`] for test).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DcId(pub i16);

impl DcId {
    /// Constructs a validated positive [`DcId`], returning `None` if `id <= 0` or the bare ID is 0.
    #[must_use]
    pub const fn new(id: i16) -> Option<Self> {
        let candidate = Self(id);
        if candidate.is_valid() {
            Some(candidate)
        } else {
            None
        }
    }

    /// Returns the raw signed 16-bit identifier.
    #[must_use]
    pub const fn as_i16(self) -> i16 {
        self.0
    }

    /// Returns the positive bare DC number without test offset or media sign.
    #[must_use]
    pub const fn bare_id(self) -> i16 {
        let abs = self.0.saturating_abs();
        if abs >= TEST_DC_OFFSET {
            abs - TEST_DC_OFFSET
        } else {
            abs
        }
    }

    /// Returns `true` when this identifier carries the [`TEST_DC_OFFSET`] test marker.
    #[must_use]
    pub const fn is_test(self) -> bool {
        self.0.saturating_abs() >= TEST_DC_OFFSET
    }

    /// Returns `true` when the identifier is positive with a non-zero bare DC number.
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.0 > 0 && self.bare_id() > 0
    }

    /// Encodes this DC ID as a 32-bit integer for MTProto `p_q_inner_data_dc`.
    #[must_use]
    pub const fn wire_dc(self, env: Environment) -> i32 {
        let bare = self.bare_id() as i32;
        match env {
            Environment::Production => bare,
            Environment::Test => bare + TEST_DC_OFFSET as i32,
        }
    }
}

impl fmt::Display for DcId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DC{}", self.0)
    }
}

/// Network endpoint metadata for a Telegram data center.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DcEndpoint {
    /// Data center identifier.
    pub id: DcId,
    /// Official IPv4 address.
    pub ipv4: Ipv4Addr,
    /// Official IPv6 address when available.
    pub ipv6: Option<Ipv6Addr>,
    /// TCP port (typically `443`).
    pub port: u16,
    /// Whether this endpoint accepts only media upload/download traffic.
    pub is_media_only: bool,
}

/// Official Telegram production data centers (DC1 through DC5) on port 443.
pub const PRODUCTION_DCS: &[DcEndpoint] = &[
    DcEndpoint {
        id: DcId(1),
        ipv4: Ipv4Addr::new(149, 154, 175, 53),
        ipv6: Some(Ipv6Addr::new(
            0x2001, 0x0b28, 0xf23d, 0xf001, 0, 0, 0, 0x000a,
        )),
        port: DEFAULT_DC_PORT,
        is_media_only: false,
    },
    DcEndpoint {
        id: DcId(2),
        ipv4: Ipv4Addr::new(149, 154, 167, 51),
        ipv6: Some(Ipv6Addr::new(
            0x2001, 0x067c, 0x04e8, 0xf002, 0, 0, 0, 0x000a,
        )),
        port: DEFAULT_DC_PORT,
        is_media_only: false,
    },
    DcEndpoint {
        id: DcId(3),
        ipv4: Ipv4Addr::new(149, 154, 175, 100),
        ipv6: Some(Ipv6Addr::new(
            0x2001, 0x0b28, 0xf23d, 0xf003, 0, 0, 0, 0x000a,
        )),
        port: DEFAULT_DC_PORT,
        is_media_only: false,
    },
    DcEndpoint {
        id: DcId(4),
        ipv4: Ipv4Addr::new(149, 154, 167, 91),
        ipv6: Some(Ipv6Addr::new(
            0x2001, 0x067c, 0x04e8, 0xf004, 0, 0, 0, 0x000a,
        )),
        port: DEFAULT_DC_PORT,
        is_media_only: false,
    },
    DcEndpoint {
        id: DcId(5),
        ipv4: Ipv4Addr::new(91, 108, 56, 130),
        ipv6: Some(Ipv6Addr::new(
            0x2001, 0x0b28, 0xf23f, 0xf005, 0, 0, 0, 0x000a,
        )),
        port: DEFAULT_DC_PORT,
        is_media_only: false,
    },
];

/// Official Telegram test environment data centers (DC1 through DC3) on port 443.
pub const TEST_DCS: &[DcEndpoint] = &[
    DcEndpoint {
        id: DcId(1),
        ipv4: Ipv4Addr::new(149, 154, 175, 10),
        ipv6: Some(Ipv6Addr::new(
            0x2001, 0x0b28, 0xf23d, 0xf001, 0, 0, 0, 0x000e,
        )),
        port: DEFAULT_DC_PORT,
        is_media_only: false,
    },
    DcEndpoint {
        id: DcId(2),
        ipv4: Ipv4Addr::new(149, 154, 167, 40),
        ipv6: Some(Ipv6Addr::new(
            0x2001, 0x067c, 0x04e8, 0xf002, 0, 0, 0, 0x000e,
        )),
        port: DEFAULT_DC_PORT,
        is_media_only: false,
    },
    DcEndpoint {
        id: DcId(3),
        ipv4: Ipv4Addr::new(149, 154, 175, 117),
        ipv6: Some(Ipv6Addr::new(
            0x2001, 0x0b28, 0xf23d, 0xf003, 0, 0, 0, 0x000e,
        )),
        port: DEFAULT_DC_PORT,
        is_media_only: false,
    },
];

/// Looks up the built-in endpoint for `id` inside `env`.
#[must_use]
pub fn dc_endpoint(env: Environment, id: DcId) -> Option<DcEndpoint> {
    let bare = id.bare_id();
    let table = match env {
        Environment::Production => PRODUCTION_DCS,
        Environment::Test => TEST_DCS,
    };
    table.iter().copied().find(|ep| ep.id.as_i16() == bare)
}
