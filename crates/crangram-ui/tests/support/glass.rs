use cranpose::{LayoutBox, prelude::Point};
use cranpose_ui_graphics::RenderEffect;

use super::support::Robot;

/// One number of the smallest glass under `at`.
pub(crate) fn glass_number(robot: &mut Robot, at: Point, slot: usize) -> f32 {
    read_glass(robot, at, |effect| number(effect, slot))
}

pub(crate) fn read_glass<T>(
    robot: &mut Robot,
    at: Point,
    read: impl Fn(&RenderEffect) -> Option<T>,
) -> T {
    robot
        .shell_mut()
        .with_layout_tree(|tree| glass_at(tree.expect("a laid out screen").root(), at, &read))
        .expect("a glass under the point")
        .1
}

fn glass_at<T>(
    node: &LayoutBox,
    at: Point,
    read: &impl Fn(&RenderEffect) -> Option<T>,
) -> Option<(f32, T)> {
    let slices = node.node_data.modifier_slices();
    let own = slices
        .graphics_layer()
        .filter(|_| node.rect.contains(at.x, at.y))
        .and_then(|layer| read(layer.backdrop_effect.as_ref()?))
        .map(|value| (node.rect.width * node.rect.height, value));
    node.children
        .iter()
        .filter_map(|child| glass_at(child, at, read))
        .chain(own)
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

// The shader of a glass comes last, after its blur.
fn number(effect: &RenderEffect, slot: usize) -> Option<f32> {
    match effect {
        RenderEffect::Shader { shader } => shader.uniforms().get(slot).copied(),
        RenderEffect::Chain { second, .. } => number(second, slot),
        _ => None,
    }
}
