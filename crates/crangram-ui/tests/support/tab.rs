use super::support::Robot;

pub(crate) fn assert_tabs(robot: &mut Robot, tabs: &[(&str, bool)]) {
    let tree = cranpose_testing::placed_semantics_from_shell(robot.shell_mut()).expect("screen");
    for &(tag, selected) in tabs {
        let tab = tree
            .find_by_tag(tag)
            .unwrap_or_else(|| panic!("missing tab {tag}"));
        assert_eq!(
            tab.widget_role,
            Some(cranpose::SemanticsWidgetRole::Tab),
            "{tag}"
        );
        assert_eq!(tab.selected, Some(selected), "{tag}");
        assert!(tab.clickable, "{tag}");
    }
}
