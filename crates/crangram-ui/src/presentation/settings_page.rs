//! Navigation within account settings.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsPage {
    Overview,
    Downloads,
    StarsHistory,
    StarsSubscriptions,
    Storage,
    Blocked,
    Websites,
}
