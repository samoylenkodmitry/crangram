// A polished slab. By night it is black marble with gold in its veins, by day white marble.
fn vein(p: vec2<f32>, width: f32) -> f32 {
    let d = abs(noise(p));
    return width / (width + d) ;
}

fn surface(place: Place) -> vec3<f32> {
    let p = place.at * 1.35 + vec2<f32>(0.3, 0.1);
    let bend = vec2<f32>(noise(p * 1.3), noise(p * 1.3 + vec2<f32>(7.7, 3.1)));
    let fine = vec2<f32>(noise(p * 4.1 + bend), noise(p * 4.1 + vec2<f32>(1.7, 9.2)));
    let q = p + 0.75 * bend + 0.13 * fine;
    let flow = vec2<f32>(q.x * 1.05 + q.y * 0.65, q.y * 0.62 - q.x * 0.55);

    let cloud = 0.5 + noise(flow * 1.7 + 3.0) + 0.45 * noise(q * 5.0);
    let main = vein(flow * vec2<f32>(1.25, 0.8), 0.010);
    let side = vein(flow * vec2<f32>(2.6, 1.9) + 11.0, 0.007);
    let hair = vein(q * 5.3 + 4.0, 0.012);
    let haze = smoothstep(0.15, 0.75, cloud);
    let veins = clamp(main * (0.55 + 0.6 * haze) + side * 0.55 * haze + hair * 0.16, 0.0, 1.0);

    let night = mix(vec3<f32>(0.006, 0.008, 0.012), vec3<f32>(0.030, 0.034, 0.042), haze);
    let gold = mix(vec3<f32>(0.62, 0.60, 0.58), vec3<f32>(0.86, 0.56, 0.22), smoothstep(-0.05, 0.25, bend.x + fine.y * 0.6));
    let black = mix(night, gold, veins * veins * 0.9);
    let white = mix(vec3<f32>(0.80, 0.81, 0.83), vec3<f32>(0.62, 0.64, 0.68), 1.0 - haze);
    let grey = mix(vec3<f32>(0.26, 0.28, 0.33), vec3<f32>(0.55, 0.42, 0.26), smoothstep(0.0, 0.3, bend.y));
    let pale = mix(white, grey, min(veins * 1.25, 0.9));
    let stone = mix(black, pale, place.day);

    // The polish shows a long window that slides slowly over the slab.
    let mirror = place.at + place.wave.push * 0.12 + vec2<f32>(0.0, place.surge * 1.5) + 0.006 * bend;
    let across = mirror.x * 0.80 + mirror.y * 0.42 - 0.72 - 0.16 * sin(place.drift);
    let window = smoothstep(0.34, 0.0, abs(across)) * (0.6 + 0.4 * smoothstep(0.012, 0.03, abs(across - 0.03)));
    let reach = dot(place.lamp.xy, place.lamp.xy);
    let lamp = place.lamp.z * (0.30 * exp2(-reach * 26.0) + 0.9 * exp2(-reach * 420.0));
    let gloss = 0.040 * window * (1.0 + 0.6 * place.energy) + 0.35 * lamp + 0.10 * max(place.wave.light, 0.0);
    let lit = stone * (0.82 + 0.35 * window + 1.6 * lamp) + vec3<f32>(0.85, 0.93, 1.0) * gloss;
    return exposed(lit * mix(1.15, 0.95, place.day));
}
