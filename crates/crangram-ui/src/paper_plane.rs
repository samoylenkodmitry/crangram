// The paper plane that flies over the sign-in form.

use cranpose::prelude::*;

const WHITE: Color = Color::from_rgb_u8(0xFD, 0xFD, 0xFF);
const SHADED: Color = Color::from_rgb_u8(0xEC, 0xEE, 0xF4);
const FOLD: Color = Color::from_rgb_u8(0xF0, 0x55, 0x4C);
const KEEL: Color = Color::from_rgb_u8(0xCC, 0x35, 0x31);
// The height of the plane, as a part of its width.
const HEIGHT: f32 = 0.70;

/// The plane, `width` dp wide. It rises and sinks with the water.
#[composable]
pub(crate) fn PaperPlane(width: f32) {
    let tide = crate::tide::local_tide();
    let bob = move || {
        let phase = tide.as_ref().map_or(0.0, |tide| tide.frame().wave_phase());
        GraphicsLayer {
            translation_y: 5.0 * phase.sin(),
            rotation_z: 1.6 * (phase + 0.9).sin(),
            ..GraphicsLayer::default()
        }
    };
    Canvas(
        Modifier::empty()
            .size_points(width, width * HEIGHT)
            .graphics_layer(bob),
        move |scope| {
            let at = |x: f32, y: f32| Point {
                x: x * width,
                y: y * width,
            };
            let faces: [(&[(f32, f32)], Color); 5] = [
                (&[(0.0, 0.323), (1.0, 0.0), (0.261, 0.432)], WHITE),
                (&[(1.0, 0.0), (0.649, 0.630), (0.394, 0.494)], SHADED),
                (&[(0.261, 0.432), (1.0, 0.0), (0.394, 0.494)], FOLD),
                (&[(0.261, 0.432), (0.394, 0.494), (0.292, 0.665)], KEEL),
                (&[(0.394, 0.494), (0.442, 0.520), (0.292, 0.665)], FOLD),
            ];
            for (corners, colour) in faces {
                let mut face = Path::new();
                for (index, (x, y)) in corners.iter().enumerate() {
                    if index == 0 {
                        face.move_to(at(*x, *y));
                    } else {
                        face.line_to(at(*x, *y));
                    }
                }
                face.close();
                scope.draw_path(&face, Brush::solid(colour), DrawStyle::Fill);
            }
        },
    );
}
