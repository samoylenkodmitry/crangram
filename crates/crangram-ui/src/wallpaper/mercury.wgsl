// Liquid metal. Every slope of the surface mirrors a studio: a floor, a wall and long soft
// lamps.
fn height(p: vec2<f32>, drift: f32) -> f32 {
    let sway = 0.20 * turned(drift);
    let warp = vec2<f32>(noise(p * 1.1 + sway), noise(p * 1.1 + vec2<f32>(3.1, 7.4) - sway.yx));
    let q = p + 0.85 * warp;
    let flow = q.y * 4.4 - q.x * 3.4;
    return 0.115 * sin(flow + 0.8 * sin(q.x * 3.1 + drift)) + 0.050 * sin(flow * 1.9 + q.x * 3.7 + 2.0)
        + 0.16 * warp.x;
}

fn studio(r: vec3<f32>, day: f32) -> vec3<f32> {
    let up = -r.y * 0.90 - r.x * 0.44;
    let sky = smoothstep(-0.16, 0.95, up);
    // Two long lamps with soft sides, and a thin dark line where the wall meets the floor.
    let near = exp2(-squared((up - 0.36) * 5.2));
    let far = exp2(-squared((up - 0.86) * 8.0));
    let low = exp2(-squared((up + 0.62) * 4.4));
    let line = exp2(-squared((up + 0.06) * 13.0));
    let cool = 0.5 + 0.5 * r.x;
    let night = vec3<f32>(0.012, 0.016, 0.026) + vec3<f32>(0.06, 0.08, 0.13) * sky
        + near * near * near * mix(vec3<f32>(0.34, 0.35, 0.38), vec3<f32>(0.14, 0.27, 0.52), cool)
        + far * vec3<f32>(0.16, 0.20, 0.29)
        + low * mix(vec3<f32>(0.10, 0.09, 0.15), vec3<f32>(0.03, 0.09, 0.22), cool);
    let noon = vec3<f32>(0.34, 0.38, 0.44) + vec3<f32>(0.18, 0.19, 0.20) * sky
        + near * vec3<f32>(0.95, 0.94, 0.92)
        + far * vec3<f32>(0.40, 0.42, 0.45)
        + low * vec3<f32>(0.42, 0.43, 0.46);
    return mix(night, noon, day) * (1.0 - mix(0.75, 0.62, day) * line);
}

fn surface(place: Place) -> vec3<f32> {
    let p = place.at + place.wave.push * 0.03 + vec2<f32>(0.0, place.surge);
    let e = 0.004;
    let h = height(p, place.drift);
    let grad = (vec2<f32>(height(p + vec2<f32>(e, 0.0), place.drift), height(p + vec2<f32>(0.0, e), place.drift)) - h) / e;
    let n = normalize(vec3<f32>(-(grad * 0.80 - place.wave.push * 0.8), 1.0));
    // The eye stands close, so the mirrored room turns from edge to edge of a flat place.
    let eye = normalize(vec3<f32>((place.uv - vec2<f32>(0.5, 0.3)) * place.scale * 0.32, -1.0));
    let r = reflect(eye, n);
    let lamp = normalize(vec3<f32>(place.lamp.xy, 0.35));
    let glint = place.lamp.z * 1.2 * pow(max(dot(r, lamp), 0.0), 40.0);
    let light = studio(r, place.day) + glint * vec3<f32>(0.8, 0.92, 1.0);
    let rim = 1.0 + 0.7 * pow(1.0 - n.z, 1.5);
    return exposed(light * rim * vec3<f32>(0.93, 0.96, 1.0) * mix(0.85, 0.95, place.day));
}
