// A clearing in a winter forest. Snow falls in four depths, and the ground sparkles.
fn ridge(x: f32, seed: f32, rough: f32) -> f32 {
    return 0.5 * sin(x * 2.3 + seed) + 0.3 * sin(x * 5.1 + seed * 1.7) + rough * sin(x * 17.0 + seed * 2.3);
}

// How much of a row of firs covers the place. `p.y` grows upwards from the foot of the row.
fn firs(p: vec2<f32>, width: f32, tallest: f32, seed: f32) -> vec2<f32> {
    let column = floor(p.x / width);
    var cover = 0.0;
    var snow = 0.0;
    for (var i = -1; i <= 1; i++) {
        let id = column + f32(i);
        let lot = hash(vec2<f32>(id, seed));
        let tall = tallest * (0.55 + 0.45 * lot.x);
        let middle = (id + 0.5 + 0.5 * (lot.y - 0.5)) * width;
        let up = p.y / tall;
        if (up > 1.0 || up < -0.4) {
            continue;
        }
        let tier = fract(up * 7.0 + lot.z);
        let side = (p.x - middle) / (tall * 0.20);
        // Every tier hangs down at its tips.
        let half_wide = (1.0 - up) * (0.62 + 0.42 * (1.0 - tier)) + 0.02;
        let ragged = 0.09 * noise(vec2<f32>(p.x, p.y) * 260.0 + id * 7.0);
        let inside = smoothstep(0.05, -0.05, abs(side) - half_wide + ragged);
        cover = max(cover, inside);
        snow = max(snow, inside * smoothstep(0.62, 0.90, tier + 0.35 * ragged - 0.12 * abs(side)));
    }
    return vec2<f32>(cover, snow);
}

fn surface(place: Place) -> vec3<f32> {
    let tall = place.scale.y;
    let p = vec2<f32>(place.at.x, place.at.y);
    let day = place.day;
    let up = 1.0 - place.uv.y;

    let near = (0.27 + 0.040 * ridge(p.x, 9.0, 0.10)) * tall - up * tall;

    // The sky, a low moon or sun, and its light in the cold air.
    let zenith = mix(vec3<f32>(0.004, 0.011, 0.040), vec3<f32>(0.30, 0.50, 0.76), day);
    let low = mix(vec3<f32>(0.040, 0.085, 0.190), vec3<f32>(0.80, 0.86, 0.92), day);
    var colour = mix(low, zenith, smoothstep(0.32, 1.0, up));
    let orb = vec2<f32>(0.74 * place.scale.x, 0.20 * tall);
    let to_orb = length(p - orb);
    let shine = mix(vec3<f32>(0.62, 0.74, 1.0), vec3<f32>(1.0, 0.90, 0.72), day);
    colour += shine * (0.10 * exp2(-to_orb * 4.2) + 0.12 * exp2(-to_orb * 12.0));
    colour = mix(colour, mix(vec3<f32>(0.74, 0.82, 0.96), vec3<f32>(1.1, 1.05, 0.95), day), smoothstep(0.062, 0.058, to_orb));
    let star = hash(floor(p * 90.0));
    let twinkle = 0.55 + 0.45 * sin(place.drift * (4.0 + floor(star.y * 9.0)) + star.x * 6.28);
    colour += (1.0 - day) * step(0.985, star.z) * smoothstep(0.5, 0.1, length(fract(p * 90.0) - 0.5)) * twinkle * smoothstep(0.45, 0.9, up) * vec3<f32>(0.55, 0.62, 0.75);

    // Three rows of firs. The far ones drown in the cold air.
    let ground_far = 0.46 + 0.05 * ridge(p.x, 1.0, 0.2);
    let mist = mix(low, zenith, 0.35);
    for (var i = 0; i < 3 && near < 0.01 && up < 0.80; i++) {
        let k = f32(i);
        let foot = (ground_far - 0.055 * k + 0.016 * ridge(p.x, 4.0 + k, 0.3)) * tall;
        let tree = firs(vec2<f32>(p.x + 0.37 * k, up * tall - foot), 0.10 + 0.055 * k, 0.24 + 0.15 * k, 11.0 + k);
        let clear = 0.30 + 0.32 * k;
        let bark = mix(vec3<f32>(0.006, 0.016, 0.024), vec3<f32>(0.080, 0.150, 0.150), day);
        let cap = mix(vec3<f32>(0.10, 0.16, 0.30), vec3<f32>(0.86, 0.91, 0.97), day);
        colour = mix(colour, mix(mist, mix(bark, cap, tree.y), clear), tree.x);
        let hill = smoothstep(0.004, -0.004, up * tall - foot);
        let drift_light = mix(vec3<f32>(0.055, 0.095, 0.200), vec3<f32>(0.78, 0.85, 0.94), day);
        colour = mix(colour, mix(mist, drift_light * (0.8 + 0.12 * k), clear + 0.2), hill);
    }

    // The near snow: soft drifts, blue shade and single crystals that flash.
    if (near > -0.01) {
        let q = vec2<f32>(p.x * 1.1 + 2.0, near * 3.0) + place.wave.push * 0.05;
        let rise = noise_slope(q).xy + 0.35 * 2.7 * noise_slope(q * 2.7 + 4.0).xy;
        let n = normalize(vec3<f32>(-rise * 0.42, 1.0));
        let face = clamp(dot(n, normalize(vec3<f32>(0.62, -0.42, 0.50))), 0.0, 1.0);
        let shade = mix(vec3<f32>(0.026, 0.050, 0.125), vec3<f32>(0.50, 0.63, 0.84), day);
        let lit = mix(vec3<f32>(0.150, 0.215, 0.370), vec3<f32>(0.97, 0.96, 0.95), day);
        let crystal = hash(floor(p * 300.0));
        let flash = step(0.982, crystal.x) * pow(0.5 + 0.5 * sin(place.drift * (6.0 + floor(crystal.y * 8.0)) + crystal.z * 6.28), 6.0);
        let lamp = place.lamp.z * exp2(-dot(place.lamp.xy, place.lamp.xy) * 16.0);
        let snow = mix(shade, lit, face * face * 1.25) + shine * (flash * 0.45 + lamp * 0.22);
        colour = mix(colour, snow, smoothstep(-0.006, 0.006, near));
    }

    // Falling snow, the far flakes first. A ring blows it aside.
    let blown = p + place.wave.push * 0.10 + vec2<f32>(0.0, place.surge * 1.6);
    let white = mix(vec3<f32>(0.62, 0.72, 0.92), vec3<f32>(1.0), day);
    colour += white * mix(0.50, 0.75, day) * (
        0.55 * flakes(blown, 21.0, 60.0, 0.12, place.drift)
        + 0.70 * flakes(blown, 13.0, 48.0, 0.12, place.drift)
        + 0.85 * flakes(blown, 8.0, 38.0, 0.12, place.drift)
        + 0.60 * flakes(blown, 4.6, 28.0, 0.15, place.drift)
    );
    return exposed(colour * mix(1.35, 1.0, day));
}
