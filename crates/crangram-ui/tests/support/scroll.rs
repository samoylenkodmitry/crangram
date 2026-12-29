use super::support::Robot;

const STEP: f32 = 80.0;

/// Turns the wheel over the open page until the middle of `tag` is in the upper `height` points.
pub(crate) fn scroll_to(robot: &mut Robot, tag: &str, height: f32) {
    for _ in 0..30 {
        let middle = robot.find_by_tag(tag).center();
        let middle = middle.unwrap_or_else(|| panic!("no {tag} on screen"));
        if middle.y < height {
            return;
        }
        robot.mouse_move(middle.x, height * 0.7);
        robot.shell_mut().pointer_scrolled(0.0, -STEP);
        robot.wait_for_motion();
    }
    panic!("{tag} does not come into view");
}
