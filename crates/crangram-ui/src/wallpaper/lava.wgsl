// A lava field. Plates of black crust drift apart, and the melt shows between them.
fn surface(place: Place) -> vec3<f32> {
    let day = place.day;
    let sway = 0.10 * turned(place.drift);
    let p = place.at + place.wave.push * 0.030 + vec2<f32>(0.0, place.surge * 0.5);
    let bend = vec2<f32>(noise(p * 1.7 + sway), noise(p * 1.7 + vec2<f32>(6.3, 2.1) - sway.yx));
    let fine = vec2<f32>(noise(p * 6.5), noise(p * 6.5 + 8.0));
    let q = p + 0.30 * bend + 0.045 * fine;

    // The gaps between the plates, wide where the field is hot.
    let grid = q * 3.1;
    let cell = floor(grid);
    let f = grid - cell;
    var near = 8.0;
    var next = 8.0;
    var lot = vec3<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let step_to = vec2<f32>(f32(x), f32(y));
            let h = hash(cell + step_to);
            // Every plate drifts on its own small circle.
            let d = length(step_to + 0.18 + 0.64 * h.xy + (h.z - 0.5) * sway * 1.6 - f);
            if (d < near) {
                next = near;
                near = d;
                lot = h;
            } else {
                next = min(next, d);
            }
        }
    }
    let gap = next - near;
    let heat_map = 0.5 + 0.9 * noise(p * 1.1 + 3.0 - sway) + 0.25 * place.energy + 0.8 * max(place.wave.light, 0.0)
        + place.lamp.z * exp2(-dot(place.lamp.xy, place.lamp.xy) * 14.0) * 0.8;
    let heat = clamp(heat_map, 0.12, 1.4);
    let width = 0.035 + 0.085 * heat;
    let melt = smoothstep(width, width * 0.25, gap);
    let glow = exp2(-gap * (13.0 - 5.0 * min(heat, 1.0))) * heat;

    // The crust: ropes and pores with one light from above.
    let ropes = noise_slope(q * vec2<f32>(9.0, 15.0) + lot.xy * 7.0);
    let pores = noise_slope(q * 34.0);
    let rise = ropes.xy * vec2<f32>(9.0, 15.0) + 0.55 * 34.0 * pores.xy;
    let n = normalize(vec3<f32>(-rise * mix(0.070, 0.020, day), 1.0));
    let face = max(dot(n, normalize(vec3<f32>(-0.45, -0.60, 0.62))), 0.0);
    let stone = mix(vec3<f32>(0.020, 0.018, 0.020), vec3<f32>(0.62, 0.57, 0.53), day) * mix(0.65 + 0.7 * lot.x, 0.88 + 0.24 * lot.x, day);
    let edge = smoothstep(width, width + 0.12, gap);
    var colour = stone * (0.25 + 1.25 * face * face) * mix(0.35, 1.0, edge);
    colour += vec3<f32>(0.62, 0.66, 0.78) * pow(face, 22.0) * mix(0.045, 0.02, day);

    // The melt is white hot in its middle and red at its skin.
    let skin = 0.5 + 0.5 * noise(q * 13.0 + 2.0 * sway * 5.0);
    let white = melt * clamp(heat * 0.85 * (0.45 + skin), 0.0, 1.2);
    let fire = vec3<f32>(1.0, 0.10, 0.012) * melt * 0.75 + vec3<f32>(1.0, 0.42, 0.05) * white * 0.9 + vec3<f32>(0.9, 0.75, 0.35) * white * white * white * 0.55;
    // By day the melt stays pale under dark text.
    colour = mix(colour, mix(fire, vec3<f32>(1.0, 0.62, 0.34), 0.55 * day), melt);
    colour += vec3<f32>(1.0, 0.16, 0.02) * glow * mix(0.20, 0.30, day) * (1.0 - melt);
    return exposed(colour * mix(1.05, 0.95, day));
}
