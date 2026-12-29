// An oiled board. The rings of the trunk run along it, and the fibres shine across the light.
fn surface(place: Place) -> vec3<f32> {
    let p = place.at + vec2<f32>(0.13, 0.4);
    let wander = noise(vec2<f32>(p.x * 1.6, p.y * 0.55));
    let detail = noise(vec2<f32>(p.x * 7.0, p.y * 1.1));
    // The cut passes the heart of the trunk, so the rings open into arches.
    let heart = vec2<f32>((p.x - 0.62 + 0.34 * wander) * 1.0, (p.y - 1.25) * 0.16);
    let ring = length(heart) * 15.0 + 0.55 * detail + 0.8 * wander;
    let year = fract(ring);
    let late = smoothstep(0.25, 0.93, year) * smoothstep(1.0, 0.95, year);
    let seed = hash(vec2<f32>(floor(ring), 3.0)).x;

    let along = vec2<f32>(p.x + 0.03 * wander, p.y);
    let fibre = noise(along * vec2<f32>(150.0, 3.2)) + 0.6 * noise(along * vec2<f32>(330.0, 7.0));
    let pore = smoothstep(0.26, 0.46, noise(along * vec2<f32>(210.0, 9.0) + 40.0)) * (0.35 + 0.65 * late);
    let tone = 0.42 + 0.30 * noise(p * vec2<f32>(3.0, 0.7) + 9.0) + 0.22 * (seed - 0.5);
    let dark = clamp(0.62 * late + 0.17 * fibre + 0.42 - tone * 0.5, 0.0, 1.0);

    let walnut = mix(vec3<f32>(0.150, 0.066, 0.030), vec3<f32>(0.022, 0.009, 0.005), dark);
    let oak = mix(vec3<f32>(0.760, 0.560, 0.350), vec3<f32>(0.450, 0.265, 0.125), dark);
    let wood = mix(walnut, oak, place.day) * (1.0 - 0.55 * pore);

    let q = place.at + place.wave.push * 0.10 + vec2<f32>(0.0, place.surge * 1.5);
    let figure = noise(vec2<f32>(p.x * 2.2, p.y * 6.5) + 0.8 * wander);
    let band = q.y - 0.62 - 0.22 * sin(place.drift) + 0.22 * q.x + 0.24 * figure;
    let sheen = exp2(-band * band * 7.0);
    let reach = dot(place.lamp.xy, place.lamp.xy);
    let lamp = place.lamp.z * exp2(-dot(place.lamp.xy * vec2<f32>(1.0, 2.4), place.lamp.xy) * 14.0);
    let gloss = (sheen * (0.55 + 0.35 * place.energy) + 1.3 * lamp + 0.3 * max(place.wave.light, 0.0)) * (0.8 + 0.5 * fibre) * (1.0 - 0.7 * pore);
    let lit = wood * (0.85 + 1.25 * gloss) + vec3<f32>(1.0, 0.86, 0.68) * gloss * mix(0.012, 0.05, place.day) + vec3<f32>(1.0, 0.9, 0.78) * 0.10 * place.lamp.z * exp2(-reach * 300.0);
    return exposed(lit * mix(1.7, 0.95, place.day));
}
