use cranpose::{LayoutBox, liquid::LiquidScrollEdge, prelude::EdgeInsets};
use cranpose_ui_graphics::{RenderEffect, is_gradient_blur_shader};

use super::support::Robot;

// The gradient shader exposes both radii and the normalized extent of the ramp.
pub(crate) fn edge_frost(
    node: &LayoutBox,
    x: f32,
    y: f32,
    edge: LiquidScrollEdge,
) -> Option<(f32, f32)> {
    let modifiers = node.node_data.modifier_slices();
    if let Some(layer) = modifiers.graphics_layer()
        && let Some(RenderEffect::Shader { shader }) = &layer.backdrop_effect
        && is_gradient_blur_shader(shader)
        && let [outer, inner, _, start, end, ..] = shader.uniforms()
        && outer > inner
        && node.rect.contains(x, y)
    {
        let bounds = node.rect;
        let position = |fraction: f32| match edge {
            LiquidScrollEdge::Top => bounds.y + fraction * bounds.height,
            LiquidScrollEdge::Bottom => bounds.y + (1.0 - fraction) * bounds.height,
        };
        return Some((position(*start), position(*end)));
    }
    node.children
        .iter()
        .rev()
        .find_map(|child| edge_frost(child, x, y, edge))
}

pub(crate) fn insets() -> [EdgeInsets; 2] {
    [
        EdgeInsets::default(),
        EdgeInsets::from_components(0.0, 47.0, 0.0, 34.0),
    ]
}

pub(crate) fn check_header(robot: &mut Robot, control: &str, inset: f32) {
    check_header_through(robot, control, control, inset);
}

pub(crate) fn check_header_through(robot: &mut Robot, control: &str, last: &str, inset: f32) {
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    let button = robot.find_by_tag(control).bounds().expect("header control");
    assert!(button.y >= inset, "{control} under the system bar");
    let (start, end) = robot
        .shell_mut()
        .with_layout_tree(|tree| {
            edge_frost(
                tree.expect("a laid out screen").root(),
                button.x + button.width / 2.0,
                button.y + button.height / 2.0,
                LiquidScrollEdge::Top,
            )
        })
        .expect("a gradient behind the header");
    let last = robot.find_by_tag(last).bounds().expect("last control");
    let bottom = last.y + last.height;
    assert!(
        start >= bottom,
        "scrolling text can show through {control}: blur fades at {start}, control ends at {bottom}"
    );
    assert!(
        end > start && end < bottom + button.height,
        "the transition must finish near the header"
    );
}
