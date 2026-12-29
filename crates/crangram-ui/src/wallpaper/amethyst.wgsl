// The inside of a geode. Every crystal is a flat cut face over a deep one, so light jumps from
// facet to facet when the lamp moves.
struct Facet {
    // The tilt of the face.
    tilt: vec2<f32>,
    // The way to the nearest edge.
    edge: f32,
    lot: vec3<f32>,
}

fn facet(p: vec2<f32>) -> Facet {
    let cell = floor(p);
    let f = p - cell;
    var near = 8.0;
    var next = 8.0;
    var at = vec2<f32>(0.0);
    var id = vec2<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let step_to = vec2<f32>(f32(x), f32(y));
            let away = f - step_to - 0.10 - 0.80 * hash(cell + step_to).xy;
            // Edges of a cut stone are straight and lean one way.
            let d = abs(away.x * 0.86 + away.y * 0.50) * 0.62 + length(away) * 0.70;
            if (d < near) {
                next = near;
                near = d;
                at = away;
                id = cell + step_to;
            } else {
                next = min(next, d);
            }
        }
    }
    let lot = hash(id + 19.0);
    // A crystal ends in a point: six faces around its middle.
    let turn = atan2(at.y, at.x) + lot.x * 6.28;
    let face = floor(turn / 1.0471976) * 1.0471976 + 0.5236 - lot.x * 6.28;
    return Facet(turned(face) * (0.34 + 0.40 * lot.y) + (lot.yz - 0.5) * 0.35, next - near, lot);
}

fn surface(place: Place) -> vec3<f32> {
    let day = place.day;
    let bend = vec2<f32>(noise(place.at * 1.9), noise(place.at * 1.9 + 5.0));
    let p = place.at + 0.10 * bend + place.wave.push * 0.020;
    let top = facet(p * 4.6);
    let view = vec2<f32>(place.uv - 0.5) * 0.5;
    // The deep faces show through the upper ones and slide under them.
    let deep = facet(p * 7.4 + top.tilt * 0.55 + 9.0);

    let sun = normalize(vec3<f32>(-0.42 + 0.34 * cos(place.drift), -0.55 + 0.22 * sin(place.drift), 0.72));
    let half_way = normalize(sun + vec3<f32>(view, 1.0));
    let n = normalize(vec3<f32>(top.tilt - place.wave.push * 0.8, 1.0));
    let m = normalize(vec3<f32>(deep.tilt * 1.3 - place.wave.push, 1.0));
    let shine = pow(max(dot(n, half_way), 0.0), 26.0);
    let fire = pow(max(dot(m, half_way), 0.0), 12.0);
    let near = place.lamp.z * exp2(-dot(place.lamp.xy, place.lamp.xy) * 8.0);
    let to_lamp = normalize(normalize(vec3<f32>(place.lamp.xy, 0.4)) + vec3<f32>(0.0, 0.0, 1.0));
    let flash = near * (pow(max(dot(n, to_lamp), 0.0), 30.0) + 0.7 * pow(max(dot(m, to_lamp), 0.0), 16.0));

    let depth = 0.5 + 0.5 * dot(n, sun) + 0.35 * (deep.lot.z - 0.5) + 0.4 * bend.x;
    let night_low = vec3<f32>(0.010, 0.003, 0.030);
    let night_high = vec3<f32>(0.200, 0.050, 0.420);
    let day_low = vec3<f32>(0.340, 0.240, 0.560);
    let day_high = vec3<f32>(0.850, 0.780, 0.950);
    let low = mix(night_low, day_low, day);
    let high = mix(night_high, day_high, day);
    var colour = mix(low, high, smoothstep(0.25, 1.15, depth));
    colour += mix(vec3<f32>(0.30, 0.08, 0.55), vec3<f32>(0.40, 0.26, 0.52), day) * fire * 0.50;
    let ridge = smoothstep(0.055, 0.0, top.edge) * (0.4 + 0.6 * top.lot.z);
    let seam = smoothstep(0.05, 0.0, deep.edge) * 0.35;
    colour += mix(vec3<f32>(0.34, 0.22, 0.62), vec3<f32>(0.42, 0.36, 0.46), day) * (ridge * 0.55 + seam * 0.4);
    colour += vec3<f32>(0.92, 0.84, 1.0) * (shine * 0.42 + flash * mix(1.0, 0.65, day));
    let spark = step(0.990, hash(floor(p * 150.0)).x) * (0.3 * fire + flash);
    colour += vec3<f32>(1.0, 0.92, 1.0) * spark * 1.3;
    return exposed(colour * mix(0.52, 0.92, day));
}
