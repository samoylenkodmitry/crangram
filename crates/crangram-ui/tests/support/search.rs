use super::support::Robot;

/// Opens the search field of the chat list. The field takes the focus.
pub(crate) fn open_search(robot: &mut Robot) {
    assert!(robot.find_by_tag("open-search-btn").click(), "the button");
    robot.wait_for_motion();
}
