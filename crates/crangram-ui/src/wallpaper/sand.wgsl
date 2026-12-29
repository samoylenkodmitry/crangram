// Sand under a low sun. The wind built ripples, and single grains catch the light.
fn dune(p: vec2<f32>, drift: f32) -> f32 {
    let w = vec2<f32>(noise(p * 1.4), noise(p * 3.1 + 5.0));
    let across = p.y * 15.0 + p.x * 3.5 + 4.6 * w.x + 1.3 * w.y;
    let s = sin(across + 0.55 * sin(across));
    return 0.020 * s * (0.75 + 0.7 * w.y) + 0.16 * noise(p * 0.9 + 0.10 * turned(drift));
}

fn surface(place: Place) -> vec3<f32> {
    let p = place.at + place.wave.push * 0.018;
    let e = 0.003;
    let h = dune(p, place.drift);
    let grad = (vec2<f32>(dune(p + vec2<f32>(e, 0.0), place.drift), dune(p + vec2<f32>(0.0, e), place.drift)) - h) / e;
    let cell = floor(place.at * 420.0);
    let grain = hash(cell) - 0.5;
    let n = normalize(vec3<f32>(-(grad * 1.5 - place.wave.push * 0.4) + grain.xy * 0.42, 1.0));
    let sun = normalize(vec3<f32>(-0.55 + 0.18 * cos(place.drift), -0.62, 0.42));
    let face = max(dot(n, sun), 0.0);
    let sparkle = step(0.488, grain.z) * pow(max(n.z, 0.0), 4.0);
    let lamp = place.lamp.z * exp2(-dot(place.lamp.xy, place.lamp.xy) * 11.0) * max(dot(n, normalize(vec3<f32>(place.lamp.xy, 0.16))), 0.0);
    let sand = mix(vec3<f32>(0.11, 0.13, 0.19), vec3<f32>(0.80, 0.60, 0.40), place.day) * (0.92 + 0.35 * grain.x);
    let sky = mix(vec3<f32>(0.10, 0.16, 0.30), vec3<f32>(0.52, 0.60, 0.74), place.day);
    let warm = mix(vec3<f32>(0.62, 0.76, 1.0), vec3<f32>(1.0, 0.90, 0.72), place.day);
    let lit = sand * (warm * face * 1.25 + sky * 0.34 + warm * lamp * 1.6) + sparkle * warm * (face + lamp) * 0.35;
    return exposed(lit);
}
