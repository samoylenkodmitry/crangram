use cranpose::{LayoutBox, prelude::Point};
use cranpose_ui_graphics::RenderEffect;

use super::support::Robot;

/// The slot of the saturation in the shader of a glass in Cranpose.
pub(crate) const SATURATION: usize = 18;

/// One number of the smallest glass under `at`.
pub(crate) fn glass_number(robot: &mut Robot, at: Point, slot: usize) -> f32 {
    robot
        .shell_mut()
        .with_layout_tree(|tree| glass_at(tree.expect("a laid out screen").root(), at, slot))
        .expect("a glass under the point")
        .1
}

fn glass_at(node: &LayoutBox, at: Point, slot: usize) -> Option<(f32, f32)> {
    let slices = node.node_data.modifier_slices();
    let own = slices
        .graphics_layer()
        .filter(|_| node.rect.contains(at.x, at.y))
        .and_then(|layer| number(layer.backdrop_effect.as_ref()?, slot))
        .map(|value| (node.rect.width * node.rect.height, value));
    node.children
        .iter()
        .filter_map(|child| glass_at(child, at, slot))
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
