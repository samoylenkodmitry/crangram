use super::support::Robot;

pub(crate) fn hold_message(robot: &mut Robot, text: &str) {
    let at = robot.find_by_text(text).center().expect("message");
    robot
        .shell_mut()
        .set_pointer_source(cranpose::prelude::PointerSource::Touch);
    robot.mouse_move(at.x, at.y);
    robot.mouse_down();
    robot.advance_time(16_000_000);
    robot.advance_time(600_000_000);
    robot.mouse_up();
    robot.wait_for_motion();
    robot.find_by_text("Copy").assert_exists();
}
