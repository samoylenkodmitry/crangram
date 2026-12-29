// A frozen lake. Straight cracks cut deep into clear ice, and their white walls show below the
// surface. Bubbles hang at two depths.
const CRACKS = array<vec4<f32>, 7>(
    // The way across the crack, how far from the corner it runs, how deep it goes.
    vec4<f32>(0.94, 0.34, 0.62, 1.0),
    vec4<f32>(-0.42, 0.91, 0.78, 0.9),
    vec4<f32>(0.75, -0.66, -0.55, 0.7),
    vec4<f32>(0.20, 0.98, 1.62, 1.0),
    vec4<f32>(0.99, -0.14, 0.18, 0.5),
    vec4<f32>(0.62, 0.78, 2.05, 0.8),
    vec4<f32>(-0.70, 0.71, 0.28, 0.4),
);

fn bubbles(p: vec2<f32>, seed: f32) -> f32 {
    let cell = floor(p);
    let lot = hash(cell + seed);
    let r = 0.05 + 0.30 * lot.z * lot.z;
    let d = length(p - cell - 0.32 - 0.36 * lot.xy) / r;
    return step(0.62, lot.x) * smoothstep(1.0, 0.86, d) * (0.25 + 0.75 * smoothstep(0.35, 0.95, d));
}

fn surface(place: Place) -> vec3<f32> {
    let day = place.day;
    let p = place.at + place.wave.push * 0.030;
    // Deep things slide against the ones above them.
    let slide = 0.022 * turned(place.drift) + (place.uv - 0.5) * 0.10 + vec2<f32>(0.0, place.surge);
    let bend = vec2<f32>(noise(p * 1.4), noise(p * 1.4 + 7.0));
    let jag = vec2<f32>(noise(p * 5.0), noise(p * 5.0 + 3.0));
    let deep = p + 0.45 * bend + slide * 1.6;
    let cloud = clamp(0.5 + 0.8 * noise(deep * 1.5 + 2.0) + 0.3 * noise(deep * 4.0), 0.0, 1.0);

    // Every crack shifts the ice behind it a little, so the next cracks break there.
    var line = 0.0;
    var wall = 0.0;
    var q = p + 0.055 * jag + 0.10 * bend;
    for (var i = 0; i < 7; i++) {
        let crack = CRACKS[i];
        let away = dot(q, crack.xy) - crack.z;
        let broken = 0.55 + 0.45 * sin(dot(q, vec2<f32>(-crack.y, crack.x)) * 3.1 + f32(i) * 2.0);
        line = max(line, broken * 0.0035 / (0.0035 + abs(away)));
        // The wall leans away from the eye.
        let lean = dot(slide, crack.xy) * 1.5 + 0.055 * select(-1.0, 1.0, i % 2 == 0);
        let along = away / lean;
        let sheet = step(0.0, along) * smoothstep(1.0, 0.0, along);
        wall += sheet * broken * crack.w * (0.62 + 0.70 * jag.x + 0.5 * bend.y);
        q += vec2<f32>(-crack.y, crack.x) * 0.11 * sign(away);
    }
    wall = clamp(wall, 0.0, 1.2);

    let night = mix(vec3<f32>(0.002, 0.013, 0.030), vec3<f32>(0.010, 0.090, 0.150), cloud);
    let noon = mix(vec3<f32>(0.13, 0.38, 0.52), vec3<f32>(0.45, 0.72, 0.82), cloud);
    let white = mix(vec3<f32>(0.34, 0.58, 0.72), vec3<f32>(0.94, 0.98, 1.0), day);
    var colour = mix(night, noon, day);
    colour = mix(colour, mix(vec3<f32>(0.060, 0.230, 0.330), vec3<f32>(0.80, 0.93, 0.97), day), wall * 0.62);
    let air = bubbles(deep * 9.0, 3.0) * 0.55 + bubbles(p * 6.0 + slide * 3.0, 8.0) * 0.8;
    colour += white * air * mix(0.16, 0.20, day) * smoothstep(0.25, 0.75, cloud);
    colour = mix(colour, white, clamp(line * line * 0.9, 0.0, 1.0));

    // Snow dust lies on the ice, and the sky slides over its polish.
    let dust = smoothstep(0.16, 0.60, noise(p * 2.2 + 12.0) + 0.35 * noise(p * 26.0));
    colour = mix(colour, white * mix(0.50, 0.97, day), dust * mix(0.22, 0.45, day));
    let mirror = place.at + place.wave.push * 0.12 + 0.03 * bend + vec2<f32>(0.0, place.surge * 1.5);
    let across = mirror.y * 0.75 - mirror.x * 0.35 - 0.42 - 0.18 * sin(place.drift);
    let sky = exp2(-across * across * 9.0) * (1.0 - dust);
    let reach = dot(place.lamp.xy, place.lamp.xy);
    let lamp = place.lamp.z * (0.30 * exp2(-reach * 24.0) + 0.8 * exp2(-reach * 380.0));
    colour += vec3<f32>(0.45, 0.80, 1.0) * (sky * mix(0.045, 0.10, day) * (1.0 + place.energy) + lamp * 0.42 + 0.10 * max(place.wave.light, 0.0));
    colour += white * lamp * (wall + line) * 0.6;
    return exposed(colour * mix(1.25, 0.95, day));
}
