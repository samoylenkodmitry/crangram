// A wall of small painted tiles in the way of southern Spain. Each one carries a quarter turn
// ornament that meets its neighbours at the edges. A tap turns a tile to the next ornament.
fn ring(d: f32, r: f32, w: f32, soft: f32) -> f32 {
    return smoothstep(w + soft, w, abs(d - r));
}

fn petal(q: vec2<f32>, along: f32, wide: f32, soft: f32) -> f32 {
    let t = q.x / along;
    let half_wide = wide * sqrt(max(t * (1.0 - t), 0.0)) * 2.0;
    return smoothstep(soft, -soft, abs(q.y) - half_wide) * step(0.0, t) * step(t, 1.0);
}

// How much of the first, second and third glaze lies at `q`, which runs from -1 to 1.
fn ornament(kind: f32, q: vec2<f32>, soft: f32) -> vec3<f32> {
    let r = length(q);
    let a = abs(q);
    let corner = length(a - 1.0);
    let turn = atan2(q.y, q.x);
    let diagonal = abs(a.x - a.y) * 0.7071;
    let eighth = abs(fract(turn / 0.7853982) - 0.5) * 0.7853982;
    let quarter = (fract(turn / 1.5707963) - 0.5) * 1.5707963;
    let leaf = r * vec2<f32>(cos(quarter), sin(quarter));
    let half_leaf = (fract(turn / 1.5707963 + 0.5) - 0.5) * 1.5707963;
    let cross_leaf = r * vec2<f32>(cos(half_leaf), sin(half_leaf));
    var out = vec3<f32>(0.0);
    if (kind < 1.0) {
        // Quarter rings in the corners and a flower.
        out.x = ring(corner, 0.62, 0.10, soft) + smoothstep(soft, -soft, corner - 0.26);
        out.y = petal(leaf - vec2<f32>(0.10, 0.0), 0.62, 0.13, soft);
        out.z = petal(cross_leaf - vec2<f32>(0.12, 0.0), 0.60, 0.075, soft) + ring(corner, 0.40, 0.035, soft);
    } else if (kind < 2.0) {
        // A star of eight points from two squares.
        let box = max(a.x, a.y);
        let slanted = (a.x + a.y) * 0.7071;
        let star = min(box, slanted);
        out.x = smoothstep(soft, -soft, star - 0.62) * smoothstep(-soft, soft, star - 0.50);
        out.y = smoothstep(soft, -soft, star - 0.40);
        out.z = smoothstep(soft, -soft, min(corner, min(length(a - vec2<f32>(1.0, 0.0)), length(a - vec2<f32>(0.0, 1.0)))) - 0.30)
            + smoothstep(soft, -soft, r - 0.12);
    } else if (kind < 3.0) {
        // Bands that weave over the tile.
        let band = min(abs(length(q - vec2<f32>(1.0, 1.0)) - 1.0), abs(length(q + vec2<f32>(1.0, 1.0)) - 1.0));
        out.x = smoothstep(0.20 + soft, 0.20, band);
        out.y = smoothstep(0.045 + soft, 0.045, band) ;
        out.z = smoothstep(soft, -soft, length(q - vec2<f32>(0.56, -0.56)) - 0.20) + smoothstep(soft, -soft, length(q + vec2<f32>(0.56, -0.56)) - 0.20);
    } else if (kind < 4.0) {
        // Sixteen rays around a sun.
        out.x = smoothstep(soft, -soft, eighth * r - 0.060) * smoothstep(0.30, 0.32, r) * smoothstep(0.88, 0.86, r);
        out.y = smoothstep(soft, -soft, r - 0.24) + smoothstep(soft, -soft, corner - 0.32);
        out.z = ring(r, 0.93, 0.030, soft) + ring(corner, 0.42, 0.025, soft);
    } else if (kind < 5.0) {
        // Leaves along both diagonals.
        out.x = petal(leaf - vec2<f32>(0.06, 0.0), 1.30, 0.17, soft);
        out.y = petal(cross_leaf - vec2<f32>(0.34, 0.0), 0.62, 0.15, soft) + smoothstep(soft, -soft, r - 0.11);
        out.z = smoothstep(0.012 + soft, 0.012, diagonal) * step(r, 1.25) * step(0.2, r) + ring(max(a.x, a.y), 0.94, 0.018, soft);
    } else {
        // A net of rounded squares.
        let net = length(max(a - 0.34, vec2<f32>(0.0)));
        out.x = ring(net, 0.42, 0.085, soft);
        out.y = smoothstep(soft, -soft, (a.x + a.y) * 0.7071 - 0.30) + smoothstep(soft, -soft, corner - 0.20);
        out.z = ring((a.x + a.y) * 0.7071, 0.42, 0.030, soft);
    }
    return clamp(out, vec3<f32>(0.0), vec3<f32>(1.0));
}

const GLAZE_NIGHT = array<vec3<f32>, 6>(
    vec3<f32>(0.006, 0.060, 0.085),
    vec3<f32>(0.010, 0.030, 0.110),
    vec3<f32>(0.075, 0.022, 0.012),
    vec3<f32>(0.110, 0.070, 0.012),
    vec3<f32>(0.008, 0.062, 0.038),
    vec3<f32>(0.070, 0.012, 0.034),
);
const GLAZE_DAY = array<vec3<f32>, 6>(
    vec3<f32>(0.050, 0.360, 0.420),
    vec3<f32>(0.060, 0.170, 0.480),
    vec3<f32>(0.560, 0.190, 0.090),
    vec3<f32>(0.740, 0.480, 0.110),
    vec3<f32>(0.080, 0.360, 0.220),
    vec3<f32>(0.500, 0.110, 0.200),
);

fn surface(place: Place) -> vec3<f32> {
    let day = place.day;
    let grid = place.at * SQUARES;
    let square = floor(grid);
    let lot = hash(square + 5.0);
    let taps = taps_on(square);
    // A tap turns a tile by a quarter while its glazes flow over into the next ornament.
    let turn = fract(taps);
    let eased = turn * turn * (3.0 - 2.0 * turn);
    let lift = sin(turn * 3.14159265);
    let f = grid - square;
    let q0 = (f - 0.5) * 2.0;
    let spin = turned(eased * 1.5707963);
    let grown = 1.0 + 0.36 * lift;
    let q = vec2<f32>(q0.x * spin.x + q0.y * spin.y, q0.y * spin.x - q0.x * spin.y) * grown;
    let kind = (square.x + square.y * 2.0 + floor(lot.x * 2.0) * 3.0 + floor(taps)) % 6.0;
    let soft = 5.0 * SQUARES / min(input_size().x, input_size().y);
    let glazes = mix(ornament(kind, q, soft), ornament((kind + 1.0) % 6.0, q, soft), smoothstep(0.35, 0.65, turn));

    let from_edge = 1.0 - max(abs(q.x), abs(q.y));
    let body = smoothstep(0.020, 0.045, from_edge);
    let slope_at = smoothstep(0.15, 0.03, from_edge);
    let side = select(vec2<f32>(sign(q.x), 0.0), vec2<f32>(0.0, sign(q.y)), abs(q.y) > abs(q.x));
    let dents = vec2<f32>(noise(grid * 2.9), noise(grid * 2.9 + 7.0)) * 0.07;
    let n = normalize(vec3<f32>(side * slope_at * 0.70 + dents + (lot.yz - 0.5) * 0.09 - place.wave.push * 0.8, 1.0));

    // Three glazes out of six, the same three for tiles that lie on one slant.
    let slant = i32((square.x + square.y) % 3.0);
    let pool = 0.80 + 0.40 * noise(grid * 3.0 + lot.xy * 5.0);
    let ground = mix(vec3<f32>(0.030, 0.036, 0.050), vec3<f32>(0.780, 0.740, 0.640), day) * (0.92 + 0.12 * lot.y);
    let first = mix(GLAZE_NIGHT[slant], GLAZE_DAY[slant], day);
    let second = mix(GLAZE_NIGHT[3], GLAZE_DAY[3], day);
    let third = mix(GLAZE_NIGHT[(slant + 4) % 6], GLAZE_DAY[(slant + 4) % 6], day);
    // By day the glazes stay pale under dark text.
    let strength = mix(0.92, 0.50, day);
    var colour = mix(ground, first * pool, glazes.x * strength);
    colour = mix(colour, second * pool, glazes.y * strength);
    colour = mix(colour, third * pool, glazes.z * strength);

    let sun = normalize(vec3<f32>(-0.50 + 0.12 * cos(place.drift), -0.62 + 0.10 * sin(place.drift), 0.62));
    colour *= mix(1.0, dot(n, sun) / 0.62, mix(0.80, 0.45, day));
    let across = place.at.y * 0.62 - place.at.x * 0.48 - 0.36 - 0.16 * sin(place.drift) + dot(n.xy, vec2<f32>(0.9, 1.1));
    let window = exp2(-across * across * 26.0) + 0.5 * exp2(-squared(across - 0.55) * 60.0);
    let edge = slope_at * max(dot(side, vec2<f32>(-0.6, -0.8)), 0.0);
    let reach = place.lamp.xy + n.xy * 0.18;
    let lamp = place.lamp.z * (0.30 * exp2(-dot(reach, reach) * 20.0) + 0.9 * exp2(-dot(reach, reach) * 420.0));
    let shine = mix(vec3<f32>(0.50, 0.58, 0.78), vec3<f32>(1.0, 0.97, 0.90), day);
    colour += shine * (window * mix(0.035, 0.09, day) + edge * mix(0.045, 0.16, day) + lamp * mix(0.35, 0.28, day)
        + 0.08 * max(place.wave.light, 0.0) + 0.05 * lift);

    let joint = mix(vec3<f32>(0.004, 0.005, 0.008), vec3<f32>(0.46, 0.41, 0.33), day);
    return exposed(mix(joint, colour, body) * mix(1.25, 1.0, day));
}
