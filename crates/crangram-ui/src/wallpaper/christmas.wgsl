// Fir branches with fairy lights and glass balls in front of a warm dark room. Snow falls behind
// the branches. A tap on a light gives it the next colour.
const BRANCHES: i32 = 9;
const BALLS: i32 = 5;

// Middle and radius of every ball.
const BALL_SPOTS = array<vec3<f32>, 5>(
    vec3<f32>(0.16, 0.350, 0.060),
    vec3<f32>(0.84, 0.365, 0.070),
    vec3<f32>(0.55, 0.300, 0.045),
    vec3<f32>(0.87, -0.250, 0.062),
    vec3<f32>(0.12, -0.265, 0.052),
);

// Root and tip of every branch. x is a share of the width. y counts lengths from the upper edge,
// or from the lower one when the branch grows there. The bars of the app cover both edges.
const ALL_BRANCHES = array<vec4<f32>, 9>(
    vec4<f32>(-0.10, 0.04, 0.46, 0.28),
    vec4<f32>(1.10, 0.03, 0.54, 0.27),
    vec4<f32>(0.30, -0.05, 0.66, 0.23),
    vec4<f32>(-0.12, 0.17, 0.17, 0.52),
    vec4<f32>(1.12, 0.15, 0.83, 0.51),
    vec4<f32>(-0.10, -0.10, 0.36, -0.30),
    vec4<f32>(1.10, -0.10, 0.62, -0.29),
    vec4<f32>(0.22, 0.02, 0.60, -0.19),
    vec4<f32>(0.98, 0.02, 0.44, -0.17),
);

fn on_screen(at: vec2<f32>, i: i32, scale: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(at.x * scale.x, select(at.y, scale.y + at.y, i >= 5));
}

// Needles on both sides of a twig from its root along `u`. x: cover, y: how far along a needle,
// z: which side of the twig.
fn needles(q: vec2<f32>, u: vec2<f32>, len: f32, longest: f32, seed: f32) -> vec3<f32> {
    let s = dot(q, u);
    let d = dot(q, vec2<f32>(-u.y, u.x));
    let side = select(-1.0, 1.0, d > 0.0);
    // Needles lean to the tip and get short there.
    let lean = s - abs(d) * 0.75;
    let id = floor(lean * 105.0);
    let lot = hash(vec2<f32>(id, seed + 31.0 * side));
    let reach = longest * (0.60 + 0.40 * lot.x) * smoothstep(1.06, 0.72, lean / len) * smoothstep(-0.03, 0.03, lean);
    let along = abs(d) / max(reach, 0.0001);
    let off = abs(fract(lean * 105.0) - 0.5 + 0.5 * (lot.y - 0.5) * along);
    let thin = 0.40 * (1.0 - 0.70 * along);
    let cover = smoothstep(thin + 0.14, thin - 0.08, off) * step(along, 1.0) * smoothstep(0.004, 0.012, reach);
    return vec3<f32>(cover, along, side);
}

// A branch: a twig that hangs a little, with side twigs at even steps. x: cover, y: light on it.
fn fir(q: vec2<f32>, u: vec2<f32>, len: f32, seed: f32) -> vec2<f32> {
    let main = needles(q, u, len, 0.040, seed);
    var out = vec2<f32>(main.x, 0.55 + 0.45 * smoothstep(0.35, 1.0, main.y));
    let v = vec2<f32>(-u.y, u.x);
    let s = dot(q, u);
    let side = select(-1.0, 1.0, dot(q, v) > 0.0);
    let gap = 0.066;
    // The side twig that starts below the place and the one before it.
    let first = floor((s - 0.55 * abs(dot(q, v))) / gap + 0.25 * side);
    for (var k = 0; k < 2; k++) {
        let n = first + f32(k);
        let at = (n - 0.25 * side) * gap;
        if (at < 0.02 || at > len * 0.90) {
            continue;
        }
        let lot = hash(vec2<f32>(n, seed + side));
        let twig_len = (0.150 * (1.0 - 0.62 * at / len)) * (0.8 + 0.4 * lot.x);
        let turn = 0.86 + 0.20 * (lot.y - 0.5);
        let w = normalize(u * cos(turn) + v * side * sin(turn));
        let twig = needles(q - u * at, w, twig_len, 0.034, seed + n * 3.0 + side);
        if (twig.x > out.x) {
            out = vec2<f32>(twig.x, 0.62 + 0.55 * smoothstep(0.3, 1.0, twig.y));
        }
    }
    return out;
}

const BULBS = array<vec3<f32>, 5>(
    vec3<f32>(1.0, 0.62, 0.24),
    vec3<f32>(1.0, 0.13, 0.08),
    vec3<f32>(0.10, 0.85, 0.22),
    vec3<f32>(0.10, 0.36, 1.0),
    vec3<f32>(1.0, 0.24, 0.62),
);

fn bulb_colour(pick: f32) -> vec3<f32> {
    return BULBS[i32(pick) % 5];
}

// Far lights out of focus.
fn bokeh(p: vec2<f32>, cells: f32, drift: f32, seed: f32) -> vec3<f32> {
    let q = p * cells + seed;
    let cell = floor(q);
    let lot = hash(cell + seed);
    let away = length(q - cell - 0.32 - 0.36 * lot.xy);
    let r = 0.20 + 0.11 * lot.z;
    let glow = 0.75 + 0.25 * sin(drift * (2.0 + floor(lot.y * 5.0)) + lot.x * 6.28);
    return bulb_colour(floor(lot.x * 1.8)) * smoothstep(r, r * 0.55, away) * step(0.60, lot.z) * glow;
}

fn surface(place: Place) -> vec3<f32> {
    let day = place.day;
    let p = place.at + place.wave.push * 0.035 + vec2<f32>(0.0, place.surge * 0.7);
    let warm = exp2(-length((place.uv - vec2<f32>(0.5, 0.46)) * vec2<f32>(1.2, 1.6)) * 2.6);
    let wall = mix(
        vec3<f32>(0.010, 0.013, 0.024) + vec3<f32>(0.060, 0.022, 0.012) * warm,
        vec3<f32>(0.50, 0.53, 0.58) + vec3<f32>(0.34, 0.26, 0.16) * warm,
        day,
    );
    var colour = wall + (bokeh(p, 3.4, place.drift, 3.0) * 0.045 + bokeh(p, 5.6, place.drift, 8.0) * 0.028) * mix(1.0, 3.0, day);
    let blown = p + place.wave.push * 0.10;
    let white = mix(vec3<f32>(0.50, 0.58, 0.74), vec3<f32>(1.0), day);
    colour += white * mix(0.40, 0.60, day) * (
        0.55 * flakes(blown, 19.0, 56.0, 0.12, place.drift)
        + 0.72 * flakes(blown, 11.0, 44.0, 0.12, place.drift)
        + 0.85 * flakes(blown, 6.5, 32.0, 0.12, place.drift)
    );

    var lights = vec3<f32>(0.0);
    var bulbs = vec4<f32>(0.0);
    for (var i = 0; i < BRANCHES; i++) {
        let b = ALL_BRANCHES[i];
        let sway = 0.006 * vec2<f32>(sin(place.drift * 3.0 + f32(i)), cos(place.drift * 2.0 + f32(i) * 1.7));
        let root = on_screen(b.xy, i, place.scale);
        let tip = on_screen(b.zw, i, place.scale) + sway;
        let q = p - root;
        let way = tip - root;
        let len = length(way);
        let u = way / len;
        let v = vec2<f32>(-u.y, u.x);
        let s = dot(q, u);
        let t = clamp(s / len, 0.0, 1.0);
        let bent = q + v * 0.05 * sin(t * 3.14159) * len;
        if (abs(dot(bent, v)) > 0.20 || s < -0.05 || s > len + 0.12) {
            continue;
        }
        // A layer of needles in the shade under the lit one.
        let under = fir(bent + vec2<f32>(0.016, -0.014), u, len, f32(i) + 40.0);
        let top = fir(bent, u, len, f32(i));
        let dark = mix(vec3<f32>(0.002, 0.009, 0.007), vec3<f32>(0.014, 0.055, 0.030), day);
        let green = mix(vec3<f32>(0.010, 0.046, 0.026), vec3<f32>(0.055, 0.190, 0.080), day);
        let frost = mix(vec3<f32>(0.060, 0.120, 0.130), vec3<f32>(0.42, 0.60, 0.52), day);
        colour = mix(colour, dark, under.x * 0.95);
        colour = mix(colour, mix(green * top.y, frost, smoothstep(0.82, 1.17, top.y) * 0.40), top.x);

        // Lights sit along the wire, now left and now right of the twig.
        let gap = 0.105;
        let near = clamp(round(s / gap), 1.0, floor(len / gap));
        for (var k = -1; k <= 1; k++) {
            let n = near + f32(k);
            if (n < 1.0 || n * gap > len) {
                continue;
            }
            let t = n * gap / len;
            let hang = 0.05 * sin(t * 3.14159) * len;
            let across = (0.030 * select(-1.0, 1.0, fract(n * 0.5) > 0.25) - hang);
            let at = root + u * n * gap + v * across;
            let lot = hash(vec2<f32>(n, f32(i) + 5.0));
            let pick = floor(lot.x * 5.0) + floor(picked(at) + 0.5);
            let blink = 0.62 + 0.38 * sin(place.drift * (4.0 + floor(lot.y * 6.0)) + lot.z * 6.28);
            let hue = bulb_colour(pick);
            let d = length(p - at);
            lights += hue * blink * (0.055 * exp2(-d * 26.0) + 0.16 * exp2(-d * 90.0));
            let body = smoothstep(0.0105, 0.0080, length((p - at) * vec2<f32>(1.15, 0.85)));
            if (body > bulbs.a) {
                bulbs = vec4<f32>(mix(hue, vec3<f32>(1.0, 0.95, 0.85), smoothstep(0.009, 0.0, d) * 0.85) * (0.75 + 0.75 * blink), body);
            }
        }
    }
    colour += lights * mix(1.0, 0.75, day);

    // Glass balls. Each mirrors the room, a window and the lights around it.
    for (var i = 0; i < BALLS; i++) {
        let spot = BALL_SPOTS[i];
        let swing = 0.010 * sin(place.drift * (3.0 + f32(i % 3)) + f32(i) * 2.0) + place.wave.light * 0.012;
        let at = vec2<f32>(spot.x * place.scale.x + swing, select(spot.y, place.scale.y + spot.y, i >= 3));
        let q = (p - at) / spot.z;
        let r = length(q);
        if (abs(q.x) > 1.2 || q.y > 1.0 || q.y < -3.2) {
            continue;
        }
        // The two lower balls lie on their branches.
        let string = step(f32(i), 2.5) * smoothstep(0.0022, 0.0010, abs(p.x - at.x + (p.y - at.y + spot.z) * swing * 4.0)) * step(p.y, at.y - spot.z) * step(at.y - spot.z - 0.10, p.y);
        colour = mix(colour, mix(vec3<f32>(0.18, 0.13, 0.06), vec3<f32>(0.42, 0.33, 0.18), day), string);
        let cap = smoothstep(0.03, 0.0, max(abs(q.x) - 0.17, abs(q.y + 1.03) - 0.10));
        colour = mix(colour, vec3<f32>(0.55, 0.38, 0.14) * (0.6 + 0.9 * smoothstep(0.17, 0.0, abs(q.x + 0.05))), cap);
        if (r > 1.0) {
            continue;
        }
        var n = vec3<f32>(q, sqrt(max(1.0 - r * r, 0.0)));
        let view = reflect(vec3<f32>(0.0, 0.0, -1.0), n);
        let hue = pow(bulb_colour(f32(i % 5) + 1.0 + floor(picked(at) + 0.5)), vec3<f32>(1.3));
        let sky = 0.5 - 0.5 * view.y;
        let window = smoothstep(0.03, 0.0, max(abs(view.x + 0.48) - 0.20, abs(view.y + 0.52) - 0.24))
            * smoothstep(0.008, 0.024, abs(view.x + 0.48)) * smoothstep(0.008, 0.024, abs(view.y + 0.50));
        let rim = pow(1.0 - n.z, 3.0);
        let spark = bokeh(view.xy * 0.42 + 2.0, 7.0, place.drift, 2.0 + f32(i));
        let body = hue * (0.05 + 0.42 * sky * sky + 0.20 * n.z) + hue * rim * 0.35;
        let glass = body * mix(1.0, 1.5, day) + spark * 0.30 + window * vec3<f32>(0.85, 0.92, 1.0) * mix(0.55, 0.95, day) + vec3<f32>(0.35, 0.40, 0.50) * rim * 0.35;
        colour = mix(colour, glass, smoothstep(1.0, 0.975, r));
    }
    colour = mix(colour, bulbs.rgb, bulbs.a);
    // By day the branches and the balls stay pale under dark text.
    colour = mix(colour, wall, 0.24 * day);
    let lamp = place.lamp.z * exp2(-dot(place.lamp.xy, place.lamp.xy) * 14.0);
    colour += vec3<f32>(1.0, 0.72, 0.42) * lamp * mix(0.05, 0.10, day);
    return exposed(colour * mix(1.5, 0.95, day));
}
