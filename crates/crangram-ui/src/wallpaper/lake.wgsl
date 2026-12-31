// A mountain lake at dusk, and on a misty morning by day. A ring runs over the water and breaks what
// it mirrors.
//
// The scene has its own lengths: `x` runs from the middle of the window and `y` up from the far shore.
// A window that is wide for its height shows more of the shore and nothing larger.
const SHORE: f32 = 0.30;
const SKY_ROOM: f32 = 0.65;
// The place of the light that is about to set, and of the cabin.
const SUN: vec2<f32> = vec2<f32>(0.285, 0.045);
const CABIN: vec2<f32> = vec2<f32>(-0.255, 0.016);

fn dusk_or_day(dusk: vec3<f32>, noon: vec3<f32>, day: f32) -> vec3<f32> {
    return mix(dusk, noon, day);
}

fn turned_by(p: vec2<f32>, angle: f32) -> vec2<f32> {
    let way = turned(angle);
    return vec2<f32>(p.x * way.x - p.y * way.y, p.x * way.y + p.y * way.x);
}

fn sky(q: vec2<f32>, day: f32) -> vec3<f32> {
    let up = clamp(q.y / SKY_ROOM, 0.0, 1.2);
    let zenith = dusk_or_day(vec3<f32>(0.0065, 0.0155, 0.0480), vec3<f32>(0.40, 0.58, 0.80), day);
    let middle = dusk_or_day(vec3<f32>(0.0270, 0.0400, 0.0980), vec3<f32>(0.66, 0.77, 0.88), day);
    let low = dusk_or_day(vec3<f32>(0.1050, 0.0620, 0.0900), vec3<f32>(0.96, 0.90, 0.84), day);
    var colour = mix(low, middle, smoothstep(0.0, 0.48, up));
    colour = mix(colour, zenith, smoothstep(0.36, 1.0, up));
    let to_sun = (q - SUN) * vec2<f32>(0.75, 1.5);
    let near = exp2(-dot(to_sun, to_sun) * 12.0);
    return colour + dusk_or_day(vec3<f32>(0.200, 0.074, 0.030), vec3<f32>(0.22, 0.14, 0.05), day) * near;
}

fn clouds(q: vec2<f32>, day: f32, drift: f32) -> vec4<f32> {
    let slow = 0.05 * turned(drift);
    let p = q * vec2<f32>(1.9, 6.4) + slow + vec2<f32>(4.7, 1.3);
    let bend = vec2<f32>(noise(p * 0.8 + 3.0), noise(p * 0.8 + 11.0));
    let a = noise(p + bend * 0.9);
    let b = noise(p * 2.3 + bend * 1.6 + 5.0 - slow * 2.0);
    let c = noise(p * 5.1 + bend * 2.2 + 9.0);
    let thick = a + 0.50 * b + 0.24 * c;
    let cover = smoothstep(-0.02, 0.44, thick) * smoothstep(0.05, 0.22, q.y);
    // The low light catches the lower edge.
    let lit = smoothstep(0.50, 0.05, thick) * exp2(-squared(q.x - SUN.x) * 3.2) * smoothstep(0.62, 0.12, q.y);
    let shade = dusk_or_day(vec3<f32>(0.0300, 0.0340, 0.0700), vec3<f32>(0.80, 0.86, 0.93), day);
    let edge = dusk_or_day(vec3<f32>(0.300, 0.112, 0.092), vec3<f32>(1.10, 1.00, 0.92), day);
    return vec4<f32>(mix(shade, edge, lit), cover * mix(0.80, 0.74, day));
}

// The bare height of the range: three cones and a long chain behind them. `p` lies on the map, and its
// second number grows away from the lake.
fn cones(p: vec2<f32>) -> f32 {
    let main = 0.400 - 0.98 * length((p - vec2<f32>(0.115, 0.42)) * vec2<f32>(1.0, 0.92));
    let left = 0.215 - 0.58 * length((p - vec2<f32>(-0.175, 0.36)) * vec2<f32>(1.0, 0.86));
    let right = 0.240 - 0.60 * length((p - vec2<f32>(0.415, 0.40)) * vec2<f32>(1.0, 0.86));
    let chain = 0.135 + 0.050 * sin(p.x * 3.3 + 0.6) + 0.024 * sin(p.x * 8.1) - 0.60 * abs(p.y - 0.60);
    let sharp = 30.0;
    return log2(exp2(main * sharp) + exp2(left * sharp) + exp2(right * sharp) + exp2(chain * sharp)) / sharp;
}

// The outline of the range above `x`, without its rocks.
fn range_at(x: f32) -> f32 {
    return cones(vec2<f32>(x, 0.42));
}

// Ribs and gullies. A steep place takes less of the small ones, as running water leaves it.
fn worn(p: vec2<f32>, octaves: i32) -> f32 {
    var q = p * vec2<f32>(5.6, 4.0) + vec2<f32>(3.42, 7.9);
    var tall = 0.0;
    var share = 1.0;
    var way = vec2<f32>(0.0);
    for (var i = 0; i < octaves; i++) {
        let n = noise_slope(q);
        way += n.xy * 0.85;
        tall += share * (0.46 - 2.0 * abs(n.z)) / (1.0 + 1.1 * dot(way, way));
        share *= 0.47;
        q = vec2<f32>(1.62 * q.x + 1.18 * q.y, -1.18 * q.x + 1.62 * q.y);
    }
    return tall;
}

fn ground(p: vec2<f32>, octaves: i32) -> f32 {
    let bare = cones(p);
    return bare + worn(p, octaves) * (0.030 + 0.30 * clamp(bare, 0.0, 0.40));
}

const MARCH: i32 = 24;
// No rock stands higher over the bare ground than this share of `worn`.
const TALLEST_ROCK: f32 = 0.62;

// The place on the map that shows at `q`, and whether there is one.
fn seen_ground(q: vec2<f32>) -> vec3<f32> {
    let step = 0.56 / f32(MARCH);
    var before = -0.02;
    for (var i = 0; i < MARCH; i++) {
        let z = 0.04 + step * (f32(i) + 0.5);
        let p = vec2<f32>(q.x * (1.0 + 0.25 * z), z);
        // The eye looks up a little, so a place far away stands lower.
        let high = q.y / (1.0 - 0.10 * z);
        let bare = cones(p);
        let rough = 0.030 + 0.30 * clamp(bare, 0.0, 0.40);
        // Most places lie far under the line of sight, whatever their rocks.
        if (bare + TALLEST_ROCK * rough < high) {
            before = bare - high;
            continue;
        }
        let over = bare + rough * worn(p, 3) - high;
        if (over > 0.0) {
            let hit = z - step * clamp(over / max(over - before, 0.0001), 0.0, 1.0);
            return vec3<f32>(q.x * (1.0 + 0.25 * hit), hit, 1.0);
        }
        before = over;
    }
    return vec3<f32>(0.0);
}

fn mountain(q: vec2<f32>, at: vec2<f32>, day: f32) -> vec3<f32> {
    let step = 0.0016;
    let here = ground(at, 5);
    let slope = vec2<f32>(ground(at + vec2<f32>(step, 0.0), 5), ground(at + vec2<f32>(0.0, step), 5)) - here;
    // Cracks and drifts too small for the outline only turn the light.
    let fine = noise_slope(at * 118.0).xy * 0.27 + noise_slope(at * 260.0 + 9.0).xy * 0.17;
    let n = normalize(vec3<f32>(-slope.x / step - fine.x, 1.0, -slope.y / step - fine.y));
    let sun = normalize(vec3<f32>(0.88, 0.30, -0.16));
    let facing = clamp(dot(n, sun), 0.0, 1.0);
    // The rock over there takes the light of this place. One look towards the sun is enough here.
    let shade = ground(at + sun.xz * 0.048, 2) - here - sun.y * 0.048;
    let open = smoothstep(0.020, -0.010, shade);
    // Snow lies where the face is not steep. It ends in tongues above the trees.
    let patchy = noise(at * 37.0);
    let snow = smoothstep(0.075, 0.150, here + 0.045 * patchy) * smoothstep(0.50, 0.66, n.y + 0.22 * patchy + 0.16 * smoothstep(0.12, 0.34, here));
    let rock = dusk_or_day(vec3<f32>(0.0110, 0.0140, 0.0260), vec3<f32>(0.33, 0.38, 0.45), day);
    let white = dusk_or_day(vec3<f32>(0.0250, 0.0365, 0.0860), vec3<f32>(0.56, 0.69, 0.86), day);
    let glow = dusk_or_day(vec3<f32>(0.305, 0.118, 0.096), vec3<f32>(0.80, 0.68, 0.50), day);
    let body = mix(rock, white, snow);
    let colour = body * (0.40 + 0.75 * n.y) + glow * mix(0.20, 0.80, snow) * pow(facing, 1.3) * open;
    let haze = dusk_or_day(vec3<f32>(0.046, 0.044, 0.082), vec3<f32>(0.86, 0.88, 0.90), day);
    return mix(colour, haze, 0.06 + 0.72 * smoothstep(0.19, 0.0, q.y) + mix(0.10, 0.22, day) * at.y);
}

// How much of a row of firs covers the place `p` above its foot.
fn pines(p: vec2<f32>, width: f32, tallest: f32, seed: f32) -> f32 {
    let column = floor(p.x / width);
    var cover = 0.0;
    for (var i = -1; i <= 1; i++) {
        let id = column + f32(i);
        let lot = hash(vec2<f32>(id, seed));
        let tall = tallest * (0.50 + 0.50 * lot.x);
        let up = p.y / tall;
        if (up > 1.0) {
            continue;
        }
        let middle = (id + 0.5 + 0.7 * (lot.y - 0.5)) * width;
        let side = abs(p.x - middle) / (tall * 0.19);
        let tier = fract(up * (8.0 + 4.0 * lot.z) + lot.z);
        let ragged = 0.30 * noise(vec2<f32>(p.x * 9.0, p.y * 30.0) / tall + id * 7.0);
        let wide = (1.0 - max(up, 0.0)) * (0.70 + 0.42 * (1.0 - tier)) + 0.03;
        cover = max(cover, smoothstep(0.10, -0.10, side - wide + ragged));
    }
    return cover;
}

fn shore_hill(x: f32) -> f32 {
    return 0.018 + 0.052 * smoothstep(0.10, 0.62, abs(x - 0.05)) + 0.007 * sin(x * 13.0) + 0.004 * sin(x * 31.0);
}

fn inside(p: vec2<f32>, half: vec2<f32>, soft: f32) -> f32 {
    let d = abs(p) - half;
    return smoothstep(soft, -soft, max(d.x, d.y));
}

// The cabin over what lies behind it. Its lamps burn at dusk.
fn cabin(q: vec2<f32>, behind: vec3<f32>, day: f32) -> vec3<f32> {
    let p = q - CABIN;
    let lamp = dusk_or_day(vec3<f32>(1.20, 0.50, 0.13), vec3<f32>(0.95, 0.74, 0.46), day);
    var colour = behind + lamp * mix(0.095, 0.0, day) * exp2(-dot(p * vec2<f32>(0.8, 1.2), p * vec2<f32>(0.8, 1.2)) * 220.0);
    if (abs(p.x) > 0.10 || p.y < -0.03 || p.y > 0.11) {
        return colour;
    }
    let soft = 0.0009;
    let wood = dusk_or_day(vec3<f32>(0.030, 0.015, 0.009), vec3<f32>(0.42, 0.31, 0.23), day);
    let logs = 0.82 + 0.18 * sin(p.y * 1300.0);
    colour = mix(colour, wood * logs, inside(p - vec2<f32>(0.0, 0.019), vec2<f32>(0.047, 0.019), soft));
    // The gable to the right, then the long roof with its snow.
    let eave = 0.066 - 0.80 * abs(p.x - 0.020);
    let gable = smoothstep(-soft, soft, eave - p.y) * inside(p - vec2<f32>(0.020, 0.030), vec2<f32>(0.031, 0.030), soft);
    colour = mix(colour, wood * 1.25 * logs, gable);
    let slant = (p.y - 0.034) * 0.55;
    let roof = inside(p - vec2<f32>(-0.016 + slant, 0.047), vec2<f32>(0.041, 0.0135), soft);
    let slate = dusk_or_day(vec3<f32>(0.020, 0.024, 0.042), vec3<f32>(0.44, 0.48, 0.54), day);
    colour = mix(colour, slate, roof);
    let rafter = smoothstep(0.0035 + soft, 0.0035 - soft, abs(p.y - eave - 0.002)) * step(abs(p.x - 0.020), 0.036);
    colour = mix(colour, slate * 1.7, rafter);
    colour = mix(colour, slate * 0.8, inside(p - vec2<f32>(-0.030, 0.064), vec2<f32>(0.0045, 0.010), soft));
    // Windows with a cross in each.
    var windows = array<vec3<f32>, 4>(
        vec3<f32>(-0.034, 0.019, 1.0),
        vec3<f32>(-0.012, 0.019, 1.0),
        vec3<f32>(0.020, 0.018, 1.25),
        vec3<f32>(0.020, 0.042, 0.65),
    );
    for (var i = 0; i < 4; i++) {
        let at = windows[i];
        let w = p - at.xy;
        let pane = inside(w, vec2<f32>(0.0062, 0.0074) * at.z, soft);
        let bar = max(smoothstep(0.0016, 0.0006, abs(w.x)), smoothstep(0.0014, 0.0006, abs(w.y)));
        colour = mix(colour, lamp * (0.62 - 14.0 * w.y) * (1.0 - 0.6 * bar), pane);
    }
    // The deck on its posts.
    colour = mix(colour, wood * 0.9, inside(p - vec2<f32>(0.004, -0.002), vec2<f32>(0.066, 0.0022), soft));
    let post = abs(fract(p.x / 0.018) - 0.5) * 0.018;
    colour = mix(colour, wood * 0.6, smoothstep(0.0016, 0.0008, post) * inside(p - vec2<f32>(0.004, -0.008), vec2<f32>(0.064, 0.006), soft));
    return colour;
}

fn land(q: vec2<f32>, day: f32, drift: f32) -> vec3<f32> {
    var colour = sky(q, day);
    let star = hash(floor(q * 95.0) + 70.0);
    let twinkle = 0.6 + 0.4 * sin(drift * (5.0 + floor(star.y * 9.0)) + star.x * 6.28);
    colour += (1.0 - day) * step(0.982, star.z) * smoothstep(0.40, 0.05, length(fract(q * 95.0) - 0.5)) * twinkle * smoothstep(0.34, 0.62, q.y) * vec3<f32>(0.10, 0.12, 0.16);
    // The young moon.
    let to_moon = q - vec2<f32>(0.235, 0.475);
    let disc = smoothstep(0.0242, 0.0230, length(to_moon));
    let bite = smoothstep(0.0212, 0.0238, length(to_moon - vec2<f32>(-0.0100, 0.0068)));
    colour += vec3<f32>(0.055, 0.060, 0.085) * (1.0 - day) * exp2(-dot(to_moon, to_moon) * 420.0);
    colour = mix(colour, dusk_or_day(vec3<f32>(0.62, 0.58, 0.50), vec3<f32>(1.0, 1.0, 1.0), day), disc * bite * mix(1.0, 0.45, day));
    let veil = clouds(q, day, drift);
    colour = mix(colour, veil.rgb, veil.a);

    if (q.y < range_at(q.x) + 0.07) {
        let at = seen_ground(q);
        if (at.z > 0.0) {
            colour = mountain(q, at.xy, day);
        }
    }

    // The forest: a far row in the haze, a row on the shore and tall trees at both ends.
    if (q.y < 0.26) {
        let haze = dusk_or_day(vec3<f32>(0.0165, 0.0230, 0.0400), vec3<f32>(0.64, 0.72, 0.75), day);
        let wood = dusk_or_day(vec3<f32>(0.0030, 0.0068, 0.0088), vec3<f32>(0.27, 0.38, 0.38), day);
        let hill = shore_hill(q.x);
        let back = q.y - hill * 1.35 - 0.004;
        colour = mix(colour, haze, max(pines(vec2<f32>(q.x + 0.31, back), 0.0125, 0.050, 3.0), smoothstep(0.002, -0.002, back)));
        colour = mix(colour, mix(haze, wood, 0.62), pines(vec2<f32>(q.x, q.y - hill * 0.8), 0.0170, 0.066, 9.0));
        let ends = smoothstep(0.22, 0.52, abs(q.x - 0.01));
        colour = mix(colour, wood, pines(vec2<f32>(q.x + 0.6, q.y - hill * 0.35 + 0.004), 0.0300, 0.062 + 0.135 * ends, 17.0));
        colour = mix(colour, wood * 0.85, smoothstep(0.002, -0.002, q.y - hill * 0.42));
        colour = cabin(q, colour, day);
        // Mist lies on the water.
        let mist = dusk_or_day(vec3<f32>(0.050, 0.044, 0.060), vec3<f32>(0.90, 0.91, 0.90), day);
        let rolls = 0.65 + 0.35 * noise(vec2<f32>(q.x * 5.0, q.y * 24.0) + 0.3 * turned(drift));
        colour = mix(colour, mist, mix(0.30, 0.66, day) * exp2(-q.y * 46.0) * rolls);
    }
    return colour;
}

// What still water shows of the land. Ripples blur it, so the rocks and the single trees are gone.
fn mirrored(q: vec2<f32>, day: f32) -> vec3<f32> {
    var colour = sky(q, day);
    let top = range_at(q.x);
    let side = smoothstep(-0.16, 0.24, q.x - 0.10);
    let face = mix(
        dusk_or_day(vec3<f32>(0.020, 0.028, 0.058), vec3<f32>(0.58, 0.67, 0.77), day),
        dusk_or_day(vec3<f32>(0.120, 0.062, 0.068), vec3<f32>(0.84, 0.82, 0.82), day),
        side * smoothstep(0.08, 0.26, q.y),
    );
    colour = mix(colour, face, smoothstep(0.016, -0.016, q.y - top));
    let ends = smoothstep(0.22, 0.52, abs(q.x - 0.01));
    let trees = shore_hill(q.x) + 0.052 + 0.080 * ends + 0.018 * sin(q.x * 90.0) * sin(q.x * 41.0);
    let wood = dusk_or_day(vec3<f32>(0.0035, 0.0085, 0.0120), vec3<f32>(0.36, 0.47, 0.47), day);
    return mix(colour, wood, smoothstep(0.018, -0.018, q.y - trees));
}

// The slope of noise that comes back after `turns` cells, so a turn of the drift closes the loop.
fn running(p: vec2<f32>, turns: f32, drift: f32) -> vec2<f32> {
    let q = p - vec2<f32>(0.0, drift / 6.2831853 * turns);
    let cell = floor(q);
    let f = q - cell;
    let s = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let ds = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    let rows = vec2<f32>(cell.y, cell.y + 1.0) - turns * floor(vec2<f32>(cell.y, cell.y + 1.0) / turns);
    let ga = hash(vec2<f32>(cell.x, rows.x)).xy * 2.0 - 1.0;
    let gb = hash(vec2<f32>(cell.x + 1.0, rows.x)).xy * 2.0 - 1.0;
    let gc = hash(vec2<f32>(cell.x, rows.y)).xy * 2.0 - 1.0;
    let gd = hash(vec2<f32>(cell.x + 1.0, rows.y)).xy * 2.0 - 1.0;
    let a = dot(ga, f);
    let b = dot(gb, f - vec2<f32>(1.0, 0.0));
    let c = dot(gc, f - vec2<f32>(0.0, 1.0));
    let d = dot(gd, f - 1.0);
    let k = a - b - c + d;
    return mix(mix(ga, gb, s.x), mix(gc, gd, s.x), s.y) + ds * vec2<f32>(b - a + k * s.y, c - a + k * s.x);
}

// Ripples at a place on the water. `far` tells how much water one pixel holds.
fn ripples(at: vec2<f32>, far: f32, drift: f32) -> vec2<f32> {
    var slope = turned_by(running(turned_by(at, 0.35) * 2.6, 13.0, drift), -0.35) * 0.55 / (1.0 + squared(far * 2.6));
    slope += 0.70 * turned_by(running(turned_by(at, -0.62) * 7.0 + 3.7, 31.0, drift), 0.62) / (1.0 + squared(far * 7.0));
    slope += 0.62 * turned_by(running(turned_by(at, 0.90) * 17.0 + 8.1, 61.0, drift), -0.90) / (1.0 + squared(far * 17.0));
    slope += 0.42 * turned_by(running(turned_by(at, -0.20) * 41.0 + 5.3, 113.0, drift), 0.20) / (1.0 + squared(far * 41.0));
    return slope;
}

// Round stones on the bed: the way out from the middle of the stone, its lot, and how much of the
// place it covers.
fn stones(p: vec2<f32>) -> vec4<f32> {
    let cell = floor(p);
    var stone = vec4<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let id = cell + vec2<f32>(f32(x), f32(y));
            let lot = hash(id + 21.0);
            let size = 0.34 + 0.34 * lot.z;
            let away = turned_by(p - id - 0.5 - 0.42 * (lot.xy * 2.0 - 1.0), lot.x * 6.28) * vec2<f32>(1.0, 1.25 + 0.4 * lot.y) / size;
            let reach = dot(away, away);
            // A large stone lies on the small ones.
            if (reach < 1.0 && lot.z >= stone.z) {
                stone = vec4<f32>(turned_by(away, -lot.x * 6.28), lot.z, smoothstep(1.0, 0.72, reach));
            }
        }
    }
    return stone;
}

fn water(place: Place, x: f32, below: f32, unit: f32, day: f32) -> vec3<f32> {
    // The eye stands above the water. A place far away lies close under the shore.
    let depth = 0.52 / (below + 0.012);
    let at = vec2<f32>(x * depth, depth);
    let far = depth * depth * 0.0032;
    let gust = 0.75 + 0.55 * noise(vec2<f32>(at.x * 0.35, at.y * 0.55) + 0.25 * turned(place.drift));
    var slope = ripples(at, far, place.drift) * gust * (0.85 + 0.75 * place.energy);
    slope += place.wave.push * vec2<f32>(1.0, 1.5) * 1.5;
    slope.y += place.surge * 5.0;

    // Low light mirrors on the water far away. Near the eye one looks through it.
    let rise = below / sqrt(1.30 + below * below);
    let mirror = 0.02 + 0.98 * pow(1.0 - clamp(rise - slope.y * 0.10, 0.0, 1.0), 5.0);
    let seen = vec2<f32>(x + slope.x * (0.012 + 0.055 * min(below * 3.0, 1.0)), abs(below * 1.02 + slope.y * (0.010 + 0.085 * min(below * 3.0, 1.0))));
    let image = mirrored(seen, day);

    // The body of the water, and the bed under its near part.
    let deep = dusk_or_day(vec3<f32>(0.0022, 0.0125, 0.0190), vec3<f32>(0.36, 0.58, 0.62), day);
    let shallow = dusk_or_day(vec3<f32>(0.0040, 0.0270, 0.0310), vec3<f32>(0.50, 0.70, 0.68), day);
    var body = mix(deep, shallow, smoothstep(0.15, 1.45, below) * (0.7 + 0.3 * gust));
    let clear = smoothstep(0.90, 1.50, below);
    if (clear > 0.0) {
        let on = at * vec2<f32>(26.0, 21.0) + slope * 0.22 + 2.0;
        var bed = stones(on);
        if (bed.w <= 0.0) {
            bed = stones(on * 2.3 + 5.0) * vec4<f32>(1.0, 1.0, 1.0, 0.6);
        }
        let lit = clamp(0.62 + 0.40 * bed.x - 0.34 * bed.y, 0.0, 1.3);
        let web = pow(clamp(1.0 - 0.9 * abs(slope.x + 0.6 * slope.y), 0.0, 1.0), 6.0);
        let grey = dusk_or_day(mix(vec3<f32>(0.0080, 0.0230, 0.0240), vec3<f32>(0.0290, 0.0330, 0.0270), fract(bed.z * 7.3)), mix(vec3<f32>(0.42, 0.57, 0.55), vec3<f32>(0.68, 0.68, 0.58), fract(bed.z * 7.3)), day);
        let gap = dusk_or_day(vec3<f32>(0.0020, 0.0085, 0.0100), vec3<f32>(0.34, 0.50, 0.50), day);
        let stony = mix(gap, grey * lit, bed.w) * (0.80 + 0.65 * web);
        body = mix(body, stony, clear * mix(0.80, 0.62, day));
    }
    var colour = mix(body, image, mirror);
    // Every ripple leans towards the sky or away.
    let lean = clamp(slope.y * 0.5, -0.6, 1.0);
    colour *= 1.0 + mix(0.55, 0.10, day) * lean;
    colour += dusk_or_day(vec3<f32>(0.0060, 0.0150, 0.0240), vec3<f32>(0.05, 0.05, 0.04), day) * max(lean, 0.0) * exp2(-below * 0.8);

    // The last light and the lamps of the cabin run towards the eye in broken lines.
    let steep = clamp(0.5 + 0.62 * slope.y, 0.0, 1.0);
    let facet = steep * steep * steep;
    let sun_line = (x + slope.x * 0.060 - SUN.x) / (0.030 + 0.026 * below);
    let sun_path = exp2(-sun_line * sun_line * 1.4) * exp2(-below * 2.1);
    let gold = dusk_or_day(vec3<f32>(0.62, 0.250, 0.075), vec3<f32>(0.42, 0.36, 0.26), day);
    colour += gold * sun_path * (0.10 + 0.95 * facet);
    let lamp_line = (x + slope.x * 0.050 - CABIN.x) / (0.034 + 0.022 * below);
    let lamp_path = exp2(-lamp_line * lamp_line * 1.6) * exp2(-below * 4.6);
    colour += dusk_or_day(vec3<f32>(0.42, 0.165, 0.040), vec3<f32>(0.10, 0.07, 0.04), day) * lamp_path * (0.12 + 0.95 * facet);

    // A ring lifts the light of the sky, and a finger brings a light of its own.
    let sky_shine = dusk_or_day(vec3<f32>(0.060, 0.110, 0.150), vec3<f32>(0.30, 0.30, 0.28), day);
    colour += sky_shine * max(place.wave.light, 0.0) * 0.55;
    let to_lamp = place.lamp.xy;
    colour += dusk_or_day(vec3<f32>(0.050, 0.125, 0.140), vec3<f32>(0.22, 0.24, 0.20), day) * place.lamp.z * exp2(-dot(to_lamp, to_lamp) * 18.0) * (0.22 + 0.95 * facet);
    return colour;
}

fn surface(place: Place) -> vec3<f32> {
    let tall = place.scale.y;
    let day = place.day;
    let shore = SHORE * tall;
    let unit = min(1.0, shore / SKY_ROOM);
    let x = (place.at.x - 0.5 * place.scale.x) / unit;
    let up = (shore - place.at.y) / unit;
    var colour: vec3<f32>;
    if (up > 0.0) {
        let q = vec2<f32>(x, up) + place.wave.push * 0.006;
        colour = land(q, day, place.drift);
        let shine = dusk_or_day(vec3<f32>(0.050, 0.070, 0.100), vec3<f32>(0.10, 0.10, 0.08), day);
        colour += shine * place.lamp.z * exp2(-dot(place.lamp.xy, place.lamp.xy) * 14.0);
    } else {
        colour = water(place, x, -up, unit, day);
        // The dark line where the water meets the shore.
        colour *= 1.0 - mix(0.55, 0.12, day) * exp2(up * 170.0);
    }
    return exposed(colour);
}
