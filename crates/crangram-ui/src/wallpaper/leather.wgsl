// Tanned leather. Creases part the skin into small domes, and wax gives every dome a dull shine.
// Returns the slope of the domes in xy and their height in z: zero in a crease and one on a dome.
fn domes(p: vec2<f32>) -> vec3<f32> {
    let cell = floor(p);
    let f = p - cell;
    var near = vec3<f32>(0.0, 0.0, 8.0);
    var next = near;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let step_to = vec2<f32>(f32(x), f32(y));
            let away = f - step_to - 0.14 - 0.72 * hash(cell + step_to).xy;
            let seed = vec3<f32>(away, dot(away, away));
            if (seed.z < near.z) {
                next = near;
                near = seed;
            } else if (seed.z < next.z) {
                next = seed;
            }
        }
    }
    let inner = max(sqrt(near.z), 0.001);
    let outer = max(sqrt(next.z), 0.001);
    let t = clamp((outer - inner - 0.02) / 0.52, 0.0, 1.0);
    let steep = 6.0 * t * (1.0 - t) / 0.52;
    return vec3<f32>((next.xy / outer - near.xy / inner) * steep, t * t * (3.0 - 2.0 * t));
}

fn wrinkles(p: vec2<f32>) -> f32 {
    return 0.055 * noise(p * 1.7) + 0.0035 * noise(p * 62.0);
}

fn surface(place: Place) -> vec3<f32> {
    let bend = vec2<f32>(noise(place.at * 3.1), noise(place.at * 3.1 + vec2<f32>(4.7, 8.1)));
    let p = place.at + 0.045 * bend + place.wave.push * 0.008;
    let e = 0.0022;
    let h = wrinkles(p);
    let soft = (vec2<f32>(wrinkles(p + vec2<f32>(e, 0.0)), wrinkles(p + vec2<f32>(0.0, e))) - h) / e;
    let skin = domes(p * 29.0);
    let grad = soft + skin.xy * 0.17;
    let n = normalize(vec3<f32>(-(grad - place.wave.push * 0.5), 1.0));
    let dome = skin.z;

    let sun = normalize(vec3<f32>(-0.42 + 0.22 * cos(place.drift), -0.58 + 0.1 * sin(place.drift), 0.66));
    let half_way = normalize(sun + vec3<f32>(0.0, 0.0, 1.0) + vec3<f32>(place.uv - 0.5, 0.0) * 0.7);
    let face = max(dot(n, sun), 0.0);
    let shine = max(dot(n, half_way), 0.0);
    let gloss = 0.10 * pow(shine, 14.0) + 0.16 * pow(shine, 70.0);
    let near = place.lamp.z * exp2(-dot(place.lamp.xy, place.lamp.xy) * 10.0);
    let lamp = normalize(vec3<f32>(place.lamp.xy, 0.30));
    let glint = near * (0.5 * max(dot(n, lamp), 0.0) + 0.9 * pow(max(dot(n, normalize(lamp + vec3<f32>(0.0, 0.0, 1.0))), 0.0), 40.0));

    let tone = 0.86 + 0.5 * noise(place.at * 2.3 + 7.0);
    let hide = mix(vec3<f32>(0.060, 0.028, 0.018), vec3<f32>(0.62, 0.36, 0.19), place.day) * tone;
    let crease = mix(0.52, 1.0, dome);
    let lit = hide * crease * (0.22 + 0.95 * face + 1.4 * glint)
        + vec3<f32>(1.0, 0.93, 0.85) * (gloss + 0.16 * glint) * crease * mix(0.42, 0.9, place.day);
    return exposed(lit * mix(1.35, 1.25, place.day));
}
