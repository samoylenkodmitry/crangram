//! Recurring price labels for the invitation and the active subscription.

pub(crate) fn billing_interval(period: std::time::Duration) -> String {
    let seconds = period.as_secs();
    let (size, unit) = [(86_400_u64, "day"), (3_600, "hour"), (60, "minute")]
        .into_iter()
        .find(|(size, _)| seconds.is_multiple_of(*size))
        .unwrap_or((1, "second"));
    let count = seconds / size;
    if count == 1 {
        format!("every {unit}")
    } else {
        format!("every {count} {unit}s")
    }
}
