use crangram_tl::api::{enums, types};

use crate::model::ChatId;

/// What the user is reporting to Telegram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReportTarget {
    /// A card returned by messages.getSponsoredMessages.
    Sponsored(crate::SponsoredKey),
    /// One or more specific cloud messages reported through Telegram's interactive `messages.report` tree.
    Messages {
        /// Chat containing the messages.
        chat: ChatId,
        /// Server message IDs being reported.
        message_ids: Vec<i32>,
    },
    /// A user, group, or channel reported via `account.reportPeer` or `messages.reportSpam`.
    Peer {
        /// Target cloud peer.
        chat: ChatId,
    },
}

impl ReportTarget {
    /// Returns the chat owning this report.
    #[must_use]
    pub const fn chat(&self) -> ChatId {
        match self {
            Self::Messages { chat, .. } | Self::Peer { chat } => *chat,
            Self::Sponsored(key) => key.chat,
        }
    }
}

/// Standard Telegram `ReportReason` categories for `account.reportPeer`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerReportReason {
    /// Unsolicited spam or scam messages.
    Spam,
    /// Violence or threats.
    Violence,
    /// Adult or pornographic content.
    Pornography,
    /// Child abuse.
    ChildAbuse,
    /// Copyright infringement.
    Copyright,
    /// Fake account or impersonation.
    Fake,
    /// Illegal drugs.
    IllegalDrugs,
    /// Personal details or doxxing.
    PersonalDetails,
    /// Other reason described in the comment.
    Other,
}

impl PeerReportReason {
    /// All peer report categories in display order.
    pub const ALL: [Self; 9] = [
        Self::Spam,
        Self::Fake,
        Self::Violence,
        Self::Pornography,
        Self::ChildAbuse,
        Self::Copyright,
        Self::IllegalDrugs,
        Self::PersonalDetails,
        Self::Other,
    ];

    /// Human-readable label shown in the peer report picker.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Spam => "Spam",
            Self::Violence => "Violence",
            Self::Pornography => "Pornography",
            Self::ChildAbuse => "Child abuse",
            Self::Copyright => "Copyright",
            Self::Fake => "Fake account or scam",
            Self::IllegalDrugs => "Illegal drugs",
            Self::PersonalDetails => "Personal details",
            Self::Other => "Other",
        }
    }

    pub(crate) const fn to_tl(self) -> enums::ReportReason {
        match self {
            Self::Spam => enums::ReportReason::InputReportReasonSpam(types::InputReportReasonSpam),
            Self::Violence => {
                enums::ReportReason::InputReportReasonViolence(types::InputReportReasonViolence)
            }
            Self::Pornography => enums::ReportReason::InputReportReasonPornography(
                types::InputReportReasonPornography,
            ),
            Self::ChildAbuse => {
                enums::ReportReason::InputReportReasonChildAbuse(types::InputReportReasonChildAbuse)
            }
            Self::Copyright => {
                enums::ReportReason::InputReportReasonCopyright(types::InputReportReasonCopyright)
            }
            Self::Fake => enums::ReportReason::InputReportReasonFake(types::InputReportReasonFake),
            Self::IllegalDrugs => enums::ReportReason::InputReportReasonIllegalDrugs(
                types::InputReportReasonIllegalDrugs,
            ),
            Self::PersonalDetails => enums::ReportReason::InputReportReasonPersonalDetails(
                types::InputReportReasonPersonalDetails,
            ),
            Self::Other => {
                enums::ReportReason::InputReportReasonOther(types::InputReportReasonOther)
            }
        }
    }
}

/// One server-supplied option from Telegram's `reportResultChooseOption`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportOption {
    /// Localized option label returned by Telegram.
    pub text: String,
    /// Opaque option token sent back in the next `messages.report` RPC.
    pub token: Vec<u8>,
}

/// Current step in an active report dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReportStep {
    /// Waiting for Telegram to return options for the reported messages.
    Loading,
    /// Telegram returned a list of report categories or sub-options (`reportResultChooseOption`).
    ChooseOption {
        /// Prompt heading supplied by Telegram.
        title: String,
        /// Server-returned choices.
        options: Vec<ReportOption>,
    },
    /// Telegram asked for an optional or required comment (`reportResultAddComment`).
    AddComment {
        /// Whether submitting an empty comment is permitted.
        optional: bool,
        /// Opaque option token sent with the final `messages.report` RPC.
        option: Vec<u8>,
    },
    /// Peer report form selecting a `PeerReportReason`, optional comment, or quick spam report.
    ChoosePeerReason,
    /// Telegram confirmed the report submission.
    Submitted {
        /// Confirmation summary shown to the user.
        summary: String,
    },
}

/// Active reporting flow rendered in the report modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportFlow {
    /// Reported messages or peer.
    pub target: ReportTarget,
    /// Display title of the chat or peer being reported.
    pub title: String,
    /// Current step in the report flow.
    pub step: ReportStep,
    /// Whether stepping back to a previous `reportResultChooseOption` level is available.
    pub can_go_back: bool,
    /// Whether a report RPC is currently in flight.
    pub submitting: bool,
    /// Last readable error from Telegram (keeps the current step interactive for retry).
    pub error: Option<String>,
}
