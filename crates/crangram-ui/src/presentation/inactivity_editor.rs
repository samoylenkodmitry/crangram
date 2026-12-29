#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum InactivityEditor {
    Closed,
    Edit,
    Review {
        current: crangram_client::InactivityDays,
        requested: crangram_client::InactivityDays,
    },
}
