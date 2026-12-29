//! Navigation within account settings.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsPage {
    Overview,
    Blocked,
    Websites,
}
