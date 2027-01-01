use cranpose::ToggleableState;

use super::support::Robot;

pub(crate) fn assert_switch(robot: &mut Robot, tag: &str, expected: ToggleableState) {
    let tree = cranpose_testing::placed_semantics_from_shell(robot.shell_mut()).expect("screen");
    let control = tree.find_by_tag(tag).expect("switch");
    assert_eq!(
        control.widget_role,
        Some(cranpose::SemanticsWidgetRole::Switch),
        "{tag}"
    );
    assert_eq!(control.toggled, Some(expected), "{tag}");
}
