use cranpose::{LayoutBox, prelude::EdgeInsets};
use cranpose_ui_graphics::{Rect, RenderEffect, is_gradient_blur_shader};

use super::support::Robot;

// Every gradient blur on the page, with the place where its ramp starts and ends.
fn gradient_blurs(node: &LayoutBox, found: &mut Vec<(Rect, [f32; 2])>) {
    let modifiers = node.node_data.modifier_slices();
    if let Some(layer) = modifiers.graphics_layer()
        && let Some(RenderEffect::Shader { shader }) = &layer.backdrop_effect
        && is_gradient_blur_shader(shader)
        && let [outer, inner, _, start, end, ..] = shader.uniforms()
        && outer > inner
    {
        let bounds = node.rect;
        found.push((
            bounds,
            [start, end].map(|part| bounds.y + part * bounds.height),
        ));
    }
    for child in &node.children {
        gradient_blurs(child, found);
    }
}

fn blurs(robot: &mut Robot) -> Vec<(Rect, [f32; 2])> {
    let mut found = Vec::new();
    robot.shell_mut().with_layout_tree(|tree| {
        gradient_blurs(tree.expect("a laid out screen").root(), &mut found);
    });
    found
}

pub(crate) fn insets() -> [EdgeInsets; 2] {
    [
        EdgeInsets::default(),
        EdgeInsets::from_components(0.0, 47.0, 0.0, 34.0),
    ]
}

/// Rows that slid under the header blur away beside a system bar of `inset`. The blur fades out
/// below `control`, and nothing blurs the other end of the screen. No `control` means that no row
/// slid there, so the background stays sharp.
pub(crate) fn check_header(robot: &mut Robot, control: Option<&str>, inset: f32) {
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    let found = blurs(robot);
    let Some(control) = control else {
        assert_eq!(found, [], "nothing lies under the header");
        return;
    };
    let button = robot.find_by_tag(control).bounds().expect("header control");
    assert!(button.y >= inset, "{control} under the system bar");
    let [(bounds, [start, end])] = found[..] else {
        panic!("one blur at the top of the page: {found:?}");
    };
    assert_eq!((bounds.y, bounds.width), (0.0, 320.0));
    let foot = button.y + button.height;
    assert!(
        (start - button.y).abs() <= 12.0,
        "it is whole above {control}"
    );
    assert!(
        end > foot && end < foot + 80.0,
        "{control} ends at {foot}, the blur at {end}"
    );
}
