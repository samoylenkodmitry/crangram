// What does not move around the lake: the range, the forest and the cabin over the shore, and under it
// the stones on the bed. It takes long to draw, so it is drawn once and `lake.wgsl` reads it. The
// light in it is `packed`, and the sky is clear.
const MARCH: i32 = 24;
// No rock stands higher over the bare ground than this share of the wear.
const TALLEST_ROCK: f32 = 0.62;

// The bare height of the range: three cones and a long chain behind them. `p` lies on the map, and its
// second number grows away from the lake.
fn cones(p: vec2<f32>) -> f32 {
    let main = 0.330 - 0.80 * length((p - vec2<f32>(0.115, 0.42)) * vec2<f32>(1.0, 0.92));
    let left = 0.170 - 0.50 * length((p - vec2<f32>(-0.175, 0.36)) * vec2<f32>(1.0, 0.86));
    let right = 0.175 - 0.50 * length((p - vec2<f32>(0.415, 0.40)) * vec2<f32>(1.0, 0.86));
    let chain = 0.135 + 0.050 * sin(p.x * 3.3 + 0.6) + 0.024 * sin(p.x * 8.1) - 0.60 * abs(p.y - 0.60);
    let sharp = 30.0;
    return log2(exp2(main * sharp) + exp2(left * sharp) + exp2(right * sharp) + exp2(chain * sharp)) / sharp;
}

// The outline of the range above `x`, without its rocks.
fn range_at(x: f32) -> f32 {
    return cones(vec2<f32>(x, 0.42));
}

// One size of ribs and gullies. A steep place takes less of the small ones, as running water leaves
// it.
struct Wear {
    at: vec2<f32>,
    way: vec2<f32>,
    share: f32,
    tall: f32,
}

fn unworn(p: vec2<f32>) -> Wear {
    return Wear(p * vec2<f32>(5.6, 4.0) + vec2<f32>(3.42, 7.9), vec2<f32>(0.0), 1.0, 0.0);
}

fn worn(before: Wear) -> Wear {
    let q = before.at;
    let n = noise_slope(q);
    let way = before.way + n.xy * 0.85;
    let tall = before.tall + before.share * (0.46 - 2.0 * abs(n.z)) / (1.0 + 1.1 * dot(way, way));
    return Wear(vec2<f32>(1.62 * q.x + 1.18 * q.y, -1.18 * q.x + 1.62 * q.y), way, before.share * 0.47, tall);
}

// How much the rocks stand out at the bare height `bare`.
fn rough_at(bare: f32) -> f32 {
    return 0.030 + 0.30 * clamp(bare, 0.0, 0.40);
}

// The height of the ground with all its rocks.
fn ground(p: vec2<f32>) -> f32 {
    var wear = unworn(p);
    for (var i = 0; i < 5; i++) {
        wear = worn(wear);
    }
    let bare = cones(p);
    return bare + wear.tall * rough_at(bare);
}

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
        let rough = rough_at(bare);
        // Most places lie far under the line of sight, whatever their rocks.
        if (bare + TALLEST_ROCK * rough < high) {
            before = bare - high;
            continue;
        }
        var wear = unworn(p);
        for (var size = 0; size < 3; size++) {
            wear = worn(wear);
        }
        let over = bare + rough * wear.tall - high;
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
    let here = ground(at);
    let slope = vec2<f32>(ground(at + vec2<f32>(step, 0.0)), ground(at + vec2<f32>(0.0, step))) - here;
    // Cracks and drifts too small for the outline only turn the light.
    let fine = noise_slope(at * 118.0).xy * 0.27 + noise_slope(at * 260.0 + 9.0).xy * 0.17;
    let n = normalize(vec3<f32>(-slope.x / step - fine.x, 1.0, -slope.y / step - fine.y));
    let sun = normalize(vec3<f32>(0.90, 0.26, -0.34));
    let facing = clamp(dot(n, sun), 0.0, 1.0);
    // The rock over there takes the light of this place. One look towards the sun is enough here.
    let there = at + sun.xz * 0.048;
    let bare = cones(there);
    let shade = bare + worn(worn(unworn(there))).tall * rough_at(bare) - here - sun.y * 0.048;
    let open = smoothstep(0.020, -0.010, shade);
    // Snow lies where the face is not steep. It ends in tongues above the trees.
    let patchy = noise(at * 37.0);
    let snow = smoothstep(0.075, 0.150, here + 0.045 * patchy) * smoothstep(0.50, 0.66, n.y + 0.22 * patchy + 0.16 * smoothstep(0.12, 0.34, here));
    let rock = dusk_or_day(vec3<f32>(0.0060, 0.0190, 0.0400), vec3<f32>(0.33, 0.38, 0.45), day);
    let white = dusk_or_day(vec3<f32>(0.0200, 0.0620, 0.1350), vec3<f32>(0.56, 0.69, 0.86), day);
    let glow = dusk_or_day(vec3<f32>(1.500, 0.460, 0.230), vec3<f32>(0.80, 0.68, 0.50), day);
    let body = mix(rock, white, snow);
    let colour = body * (0.40 + 0.75 * n.y) + glow * mix(0.20, 0.80, snow) * pow(facing, 1.3) * open;
    let haze = dusk_or_day(vec3<f32>(0.014, 0.044, 0.086), vec3<f32>(0.86, 0.88, 0.90), day);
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
    let p = (q - CABIN) / CABIN_SIZE;
    let lamp = dusk_or_day(vec3<f32>(1.20, 0.50, 0.13), vec3<f32>(0.95, 0.74, 0.46), day);
    var colour = behind + lamp * mix(0.095, 0.0, day) * exp2(-dot(p * vec2<f32>(0.8, 1.2), p * vec2<f32>(0.8, 1.2)) * 220.0);
    if (abs(p.x) > 0.10 || p.y < -0.03 || p.y > 0.11) {
        return colour;
    }
    let soft = 0.0009;
    let wood = dusk_or_day(vec3<f32>(0.120, 0.044, 0.016), vec3<f32>(0.42, 0.31, 0.23), day);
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

fn over(under: vec4<f32>, paint: vec3<f32>, cover: f32) -> vec4<f32> {
    return under * (1.0 - cover) + vec4<f32>(paint, 1.0) * cover;
}

// The range, the forest and the cabin. The sky stays clear.
fn land(q: vec2<f32>, day: f32) -> vec4<f32> {
    var shown = vec4<f32>(0.0);
    if (q.y < range_at(q.x) + 0.07) {
        let at = seen_ground(q);
        if (at.z > 0.0) {
            shown = vec4<f32>(mountain(q, at.xy, day), 1.0);
        }
    }
    // A far row of firs in the haze, a row on the shore and tall trees at both ends.
    if (q.y < 0.26) {
        let haze = dusk_or_day(vec3<f32>(0.0050, 0.0230, 0.0300), vec3<f32>(0.64, 0.72, 0.75), day);
        let wood = dusk_or_day(vec3<f32>(0.0020, 0.0110, 0.0100), vec3<f32>(0.27, 0.38, 0.38), day);
        let hill = shore_hill(q.x);
        let back = q.y - hill * 1.35 - 0.004;
        shown = over(shown, haze, max(pines(vec2<f32>(q.x + 0.31, back), 0.0125, 0.050, 3.0), smoothstep(0.002, -0.002, back)));
        shown = over(shown, mix(haze, wood, 0.62), pines(vec2<f32>(q.x, q.y - hill * 0.8), 0.0170, 0.066, 9.0));
        let ends = smoothstep(0.22, 0.52, abs(q.x - 0.01));
        shown = over(shown, wood, pines(vec2<f32>(q.x + 0.6, q.y - hill * 0.35 + 0.004), 0.0300, 0.062 + 0.135 * ends, 17.0));
        shown = over(shown, wood * 0.85, smoothstep(0.002, -0.002, q.y - hill * 0.42));
        // The lamps of the cabin light the grass before it.
        let lawn = exp2(-squared((q.x - CABIN.x - 0.05) * 7.0)) * smoothstep(0.004, -0.004, q.y - hill * 0.52);
        shown = over(shown, dusk_or_day(vec3<f32>(0.060, 0.062, 0.010), vec3<f32>(0.33, 0.42, 0.20), day) * (0.6 + 0.8 * noise(q * vec2<f32>(160.0, 420.0))), lawn);
        // The range stands behind the whole cabin.
        shown = vec4<f32>(cabin(q, shown.rgb, day) * shown.a, shown.a);
    }
    return shown;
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
            let away = turned_by(p - id - 0.5 - 0.36 * (lot.xy * 2.0 - 1.0), (lot.x - 0.5) * 0.9) * vec2<f32>(1.0, 1.25 + 0.4 * lot.y) / size;
            let reach = dot(away, away);
            // A large stone lies on the small ones.
            if (reach < 1.0 && lot.z >= stone.z) {
                stone = vec4<f32>(turned_by(away, (0.5 - lot.x) * 0.9), lot.z, smoothstep(1.0, 0.72, reach));
            }
        }
    }
    return stone;
}

// The stones that show through the near water, and the gaps between them.
fn bed(x: f32, below: f32, day: f32) -> vec4<f32> {
    if (below < 0.85) {
        return vec4<f32>(0.0);
    }
    let away = far_water(below);
    let at = BED_STONES * vec2<f32>(x * away, away) + 2.0;
    var stone = stones(at);
    if (stone.w <= 0.0) {
        stone = stones(at * 2.3 + 5.0) * vec4<f32>(1.0, 1.0, 1.0, 0.6);
    }
    let lit = clamp(0.62 + 0.40 * stone.x - 0.34 * stone.y, 0.0, 1.3);
    let kind = fract(stone.z * 7.3);
    let grey = dusk_or_day(mix(vec3<f32>(0.0100, 0.0800, 0.0760), vec3<f32>(0.1300, 0.1450, 0.0800), kind), mix(vec3<f32>(0.34, 0.50, 0.48), vec3<f32>(0.66, 0.65, 0.52), kind), day);
    let gap = dusk_or_day(vec3<f32>(0.0006, 0.0180, 0.0200), vec3<f32>(0.34, 0.50, 0.50), day);
    return vec4<f32>(mix(gap, grey * lit, stone.w), 1.0);
}

@fragment
fn effect_fs(input: VertexOutput) -> @location(0) vec4<f32> {
    let size = max(input_size(), vec2<f32>(1.0));
    let scale = size / min(size.x, size.y);
    let day = u[0].x;
    let unit = scene_unit(scale);
    let x = (input.uv.x - 0.5) * scale.x / unit;
    let up = (SHORE - input.uv.y) * scale.y / unit;
    var shown: vec4<f32>;
    if (up > 0.0) {
        shown = land(vec2<f32>(x, up), day);
    } else {
        shown = bed(x, -up, day);
    }
    if (shown.a <= 0.0) {
        return vec4<f32>(0.0);
    }
    let grain = fract(52.9829189 * fract(dot(input.uv * size, vec2<f32>(0.06711056, 0.00583715)))) - 0.5;
    return vec4<f32>(packed(shown.rgb / shown.a) + grain / 255.0, 1.0) * shown.a;
}
