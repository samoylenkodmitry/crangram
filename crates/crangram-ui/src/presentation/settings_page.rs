//! Navigation within account settings.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsPage {
    Overview,
    Section(crangram_client::SettingsSection),
    Downloads,
    QuickReplies,
    BusinessReplies,
    BusinessAddress,
    BusinessHours,
    BusinessBots,
    BusinessLinks,
    StarsHistory,
    StarsSubscriptions,
    Storage,
    Blocked,
    Websites,
}
