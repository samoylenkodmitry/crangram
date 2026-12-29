// Satin that lies in soft folds. Its threads give the light a long narrow shine across them.
const WEFT: vec2<f32> = vec2<f32>(0.848, 0.530);

fn drape(p: vec2<f32>, drift: f32) -> f32 {
    let sway = 0.22 * turned(drift);
    let warp = vec2<f32>(noise(p * 1.15 + sway), noise(p * 1.15 + vec2<f32>(5.2, 1.3) - sway.yx));
    let q = p + 0.55 * warp;
    let across = dot(q, vec2<f32>(0.83, -0.56));
    let along = dot(q, vec2<f32>(0.56, 0.83));
    let fold = across * 7.5 + 1.1 * sin(along * 2.1 + drift);
    return 0.105 * sin(fold + 0.65 * sin(fold)) + 0.040 * sin(across * 15.0 - along * 4.0 + 5.0 * warp.y)
        + 0.10 * warp.x;
}

fn surface(place: Place) -> vec3<f32> {
    let p = place.at + place.wave.push * 0.05 + vec2<f32>(0.0, place.surge);
    let e = 0.004;
    let h = drape(p, place.drift);
    let tilt = vec2<f32>(drape(p + vec2<f32>(e, 0.0), place.drift), drape(p + vec2<f32>(0.0, e), place.drift)) - h;
    let grad = tilt / e - place.wave.push * 1.2;
    let n = normalize(vec3<f32>(-grad, 1.0));
    let thread = normalize(vec3<f32>(WEFT, dot(WEFT, grad)));

    let sun = normalize(vec3<f32>(-0.45 + 0.12 * cos(place.drift), -0.62, 0.70));
    let half_way = normalize(sun + vec3<f32>(0.0, 0.0, 1.0));
    let along = dot(thread, half_way);
    let shine = sqrt(max(1.0 - along * along, 0.0));
    let face = max(dot(n, sun), 0.0);
    let hollow = smoothstep(-0.22, 0.16, h);

    let lamp = normalize(vec3<f32>(place.lamp.xy, 0.42));
    let near = place.lamp.z * exp2(-dot(place.lamp.xy, place.lamp.xy) * 7.0);
    let glint = near * pow(max(dot(n, normalize(lamp + vec3<f32>(0.0, 0.0, 1.0))), 0.0), 24.0);

    let weave = 1.0 + 0.05 * noise(place.at * vec2<f32>(210.0, 340.0));
    let dye = u[5].rgb;
    let body = dye * (0.16 + 0.75 * face * face) * mix(0.35, 1.0, hollow);
    let gloss = mix(dye, vec3<f32>(1.0), 0.45) * (0.42 * pow(shine, 22.0) * face + 0.55 * pow(shine, 160.0) * face * face);
    let lit = body + (gloss + mix(dye, vec3<f32>(1.0), 0.6) * glint * 0.6) * weave * (1.0 + 0.2 * place.energy);
    return exposed(lit * mix(0.62, 1.5, place.day));
}
