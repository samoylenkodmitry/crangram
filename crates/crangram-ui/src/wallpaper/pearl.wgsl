// Mother of pearl. Thin layers split the light, so the colours move as the surface turns.
fn layers(p: vec2<f32>, drift: f32) -> f32 {
    let sway = 0.16 * turned(drift);
    let a = noise(p * 1.1 + sway);
    let b = noise(p * 2.3 + vec2<f32>(4.0, 1.0) + 1.3 * a - sway);
    return a + 0.5 * b + 0.16 * noise(p * vec2<f32>(5.5, 7.0) + 2.4 * b);
}

fn surface(place: Place) -> vec3<f32> {
    let p = place.at + place.wave.push * 0.05 + vec2<f32>(0.0, place.surge);
    let e = 0.006;
    let h = layers(p, place.drift);
    let grad = (vec2<f32>(layers(p + vec2<f32>(e, 0.0), place.drift), layers(p + vec2<f32>(0.0, e), place.drift)) - h) / e;
    let n = normalize(vec3<f32>(-(grad * 0.30 - place.wave.push * 0.8), 1.0));
    let sun = normalize(vec3<f32>(-0.4, -0.55, 0.75));
    let half_way = normalize(sun + vec3<f32>(0.0, 0.0, 1.0));
    let film = 0.95 * h + 1.5 * (1.0 - n.z) + 0.35 * dot(n.xy, vec2<f32>(0.7, -0.7)) + 0.25 * place.energy;
    let bands = 0.5 + 0.5 * cos(6.2831853 * (film * vec3<f32>(1.0, 1.12, 1.27) + vec3<f32>(0.02, 0.30, 0.52)));
    let fire = mix(vec3<f32>(luma(bands)), bands, 0.55);
    let gloss = pow(max(dot(n, half_way), 0.0), 40.0);
    let lamp = place.lamp.z * exp2(-dot(place.lamp.xy, place.lamp.xy) * 9.0);
    let glint = lamp * pow(max(dot(n, normalize(normalize(vec3<f32>(place.lamp.xy, 0.4)) + vec3<f32>(0.0, 0.0, 1.0))), 0.0), 30.0);
    let shade = 0.55 + 0.45 * dot(n, sun);
    let night = vec3<f32>(0.012, 0.018, 0.034) + fire * fire * vec3<f32>(0.10, 0.17, 0.24) * shade * shade + gloss * (0.06 + 0.24 * fire) * 0.6;
    let day = mix(vec3<f32>(0.70, 0.69, 0.69), bands * 0.62 + 0.30, 0.42) * shade * shade + gloss * 0.30;
    let lit = mix(night, day, place.day) + glint * (0.25 + 0.75 * fire) * 0.7;
    return exposed(lit * mix(1.25, 1.0, place.day));
}
