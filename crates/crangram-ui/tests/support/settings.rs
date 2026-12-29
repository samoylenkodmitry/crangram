use super::support;

pub(crate) fn tap_setting(robot: &mut support::Robot, tag: &str) {
    let viewport = robot.find_by_tag("settings-sheet").bounds().expect("sheet");
    let row = robot.find_by_tag(tag).bounds().expect("setting");
    if row.y < viewport.y || row.y + row.height > viewport.y + viewport.height {
        let middle = viewport.y + viewport.height * 0.5;
        robot.mouse_move(viewport.x + viewport.width * 0.5, middle);
        robot
            .shell_mut()
            .pointer_scrolled(0.0, middle - row.y - row.height * 0.5);
        robot.wait_for_motion();
    }
    assert!(robot.find_by_tag(tag).click(), "{tag}");
    robot.wait_for_motion();
}
