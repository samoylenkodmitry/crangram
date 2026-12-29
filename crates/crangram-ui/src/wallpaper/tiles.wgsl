// A wall of glazed tiles with painted pictures, white by day and cobalt by night. A tap turns a
// tile around, and its back shows the next picture.
//
// The input is a sheet of four by four pictures. Its red channel tells how much paint lies there.
const SHEET: f32 = 4.0;

fn paint_at(picture: f32, at: vec2<f32>) -> f32 {
    let cell = vec2<f32>(picture % SHEET, floor(picture / SHEET));
    let inside = clamp(at, vec2<f32>(0.01), vec2<f32>(0.99));
    return textureSampleLevel(input_texture, input_sampler, (cell + inside) / SHEET, 0.0).r;
}

// The flower where four tiles meet is the last picture of the sheet.
fn corner_flower(at: vec2<f32>) -> f32 {
    let q = (abs(at - 0.5) - 0.5) * sign(at - 0.5) * 2.2 + 0.5;
    let d = abs(q - 0.5);
    return paint_at(15.0, q) * step(max(d.x, d.y), 0.49);
}

fn surface(place: Place) -> vec3<f32> {
    let day = place.day;
    let grid = place.at * SQUARES;
    let square = floor(grid);
    let lot = hash(square + 3.0);
    let taps = taps_on(square);

    // A tile turns around its upright middle. Half way it shows its edge.
    let turn = fract(taps);
    let angle = turn * 3.14159265;
    let face = cos(angle);
    let half_turned = step(0.5, turn);
    let lift = sin(angle);
    var f = grid - square;
    let wide = max(abs(face), 0.02);
    let deep = (f.x - 0.5) * sin(angle) * select(1.0, -1.0, half_turned > 0.5);
    f = vec2<f32>((f.x - 0.5) / wide, (f.y - 0.5) * (1.0 + 0.35 * deep)) + 0.5;
    // Fifteen pictures follow each other. No two neighbours show the same one.
    let shown = (square.x * 4.0 + square.y * 7.0 + (floor(taps) + half_turned)) % 15.0;
    let rock = (lot.xy - 0.5) * 0.010;

    // The glazed face: a cushion with a soft edge.
    let from_edge = min(min(f.x, 1.0 - f.x), min(f.y, 1.0 - f.y));
    let body = smoothstep(0.010, 0.022, from_edge);
    let slope_at = smoothstep(0.075, 0.012, from_edge);
    let side = select(vec2<f32>(sign(f.x - 0.5), 0.0), vec2<f32>(0.0, sign(f.y - 0.5)), abs(f.y - 0.5) > abs(f.x - 0.5));
    let dents = vec2<f32>(noise(grid * 2.3), noise(grid * 2.3 + 7.0)) * 0.05;
    let n = normalize(vec3<f32>(side * slope_at * 0.75 + dents + rock * 6.0 - place.wave.push * 0.8 + vec2<f32>(0.9 * lift * sign(face), 0.0), 1.0));

    var paint = paint_at(shown, 0.5 + (f - 0.5) * 1.02 + rock);
    paint = max(paint, corner_flower(f) * step(lift, 0.02) * 0.9);

    // White glaze is never the same white twice.
    let cloud = 0.5 + 0.5 * noise(grid * 1.7 + lot.xy * 9.0);
    let white = mix(vec3<f32>(0.80, 0.76, 0.66), vec3<f32>(0.70, 0.75, 0.82), lot.z) * (0.90 + 0.10 * cloud);
    let cobalt = mix(vec3<f32>(0.24, 0.33, 0.66), vec3<f32>(0.045, 0.075, 0.30), smoothstep(0.35, 0.95, paint));
    let noon = mix(white, cobalt, paint * 0.80);
    let deep_glaze = mix(vec3<f32>(0.006, 0.016, 0.060), vec3<f32>(0.010, 0.034, 0.105), cloud * 0.7 + lot.z * 0.3);
    let night = mix(deep_glaze, vec3<f32>(0.115, 0.190, 0.380), paint * (0.42 + 0.30 * cloud));
    var colour = mix(night, noon, day);

    let sun = normalize(vec3<f32>(-0.50 + 0.12 * cos(place.drift), -0.62 + 0.10 * sin(place.drift), 0.62));
    let facing = dot(n, sun) / 0.62;
    colour *= mix(1.0, facing, mix(0.80, 0.42, day));
    // The window slides over the glaze.
    let across = place.at.y * 0.62 - place.at.x * 0.48 - 0.36 - 0.16 * sin(place.drift) + dot(n.xy, vec2<f32>(0.9, 1.1));
    let window = exp2(-across * across * 26.0) + 0.5 * exp2(-squared(across - 0.55) * 60.0);
    let edge = slope_at * max(dot(side, vec2<f32>(-0.6, -0.8)), 0.0);
    let reach = place.lamp.xy + n.xy * 0.18;
    let lamp = place.lamp.z * (0.30 * exp2(-dot(reach, reach) * 20.0) + 0.9 * exp2(-dot(reach, reach) * 420.0));
    let shine = mix(vec3<f32>(0.42, 0.56, 0.86), vec3<f32>(1.0, 0.97, 0.90), day);
    colour += shine * (window * mix(0.040, 0.10, day) + edge * mix(0.050, 0.20, day) + lamp * mix(0.40, 0.30, day)
        + 0.09 * max(place.wave.light, 0.0) + 0.10 * lift);

    // Grout, with the shade of the tiles in it.
    let joint = mix(vec3<f32>(0.004, 0.007, 0.018), vec3<f32>(0.42, 0.39, 0.33), day);
    let shade = 0.55 + 0.45 * smoothstep(0.0, 0.03, f.x + f.y - 0.02);
    return exposed(mix(joint * shade, colour, body) * mix(1.25, 1.02, day));
}
