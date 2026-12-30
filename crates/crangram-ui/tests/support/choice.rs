use super::support::Robot;

pub(crate) struct Check {
    pub checked: bool,
    pub enabled: bool,
}

pub(crate) fn assert_checkbox(robot: &mut Robot, tag: &str, expected: Check) {
    let Check { checked, enabled } = expected;
    let tree = cranpose_testing::placed_semantics_from_shell(robot.shell_mut()).expect("screen");
    let control = tree.find_by_tag(tag).expect("checkbox");
    assert_eq!(
        control.widget_role,
        Some(cranpose::SemanticsWidgetRole::Checkbox),
        "{tag}"
    );
    assert_eq!(control.toggled, Some(checked.into()), "{tag}");
    assert_eq!(control.enabled, enabled);
    assert_eq!(control.clickable, enabled);
}
