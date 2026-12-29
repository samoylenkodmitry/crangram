// What every wallpaper shares. Everything moves with the uniforms that `tide.rs` writes:
//   u[0]     day mix, drift angle, energy, surge
//   u[1]     pointer light: position, strength; w is free
//   u[2..5]  rings: centre, front radius, strength
//   u[5]     the dye of the material
//   u[6..26] how often a person tapped each square of the wallpaper. Between two whole numbers a
//            tap still changes its square.
// Positions are fractions of the wallpaper. Lengths are fractions of its shorter side. The drift
// angle turns full circles, so a wallpaper uses it only in whole turns.
//
// A material declares `fn surface(place: Place) -> vec3<f32>`.
const RINGS: i32 = 3;
// The squares in a row across the shorter side, and the most of them along the longer side.
const SQUARES: f32 = 5.0;
const MOST_ROWS: f32 = 16.0;

struct Swell {
    push: vec2<f32>,
    light: f32,
}

struct Place {
    uv: vec2<f32>,
    // `uv` in lengths.
    at: vec2<f32>,
    scale: vec2<f32>,
    drift: f32,
    energy: f32,
    surge: f32,
    day: f32,
    wave: Swell,
    // The way to the pointer light. z is its strength.
    lamp: vec3<f32>,
}

// The rings bend the picture behind their front as a real wave does.
fn swell(uv: vec2<f32>, scale: vec2<f32>) -> Swell {
    var out = Swell(vec2<f32>(0.0), 0.0);
    for (var i = 0; i < RINGS; i++) {
        let ring = u[2 + i];
        if (ring.w <= 0.0) {
            continue;
        }
        let away = (uv - ring.xy) * scale;
        let reach = length(away);
        let front = (reach - ring.z) / (0.055 + 0.10 * ring.z);
        let wave = ring.w * exp2(-front * front * 1.8);
        out.push -= away / max(reach, 0.001) * wave * front;
        out.light += wave * (0.55 + 0.45 * front);
    }
    return out;
}

// The square that holds `at`, as its steps along x and y.
fn square_of(at: vec2<f32>) -> vec2<f32> {
    return floor(at * SQUARES);
}

fn taps_on(square: vec2<f32>) -> f32 {
    let size = input_size();
    let steps = select(square.yx, square, size.y >= size.x);
    if (steps.x < 0.0 || steps.y < 0.0 || steps.x >= SQUARES || steps.y >= MOST_ROWS) {
        return 0.0;
    }
    let index = u32(steps.y * SQUARES + steps.x);
    return u[6u + index / 4u][index % 4u];
}

// How often a person tapped the square at `at`.
fn picked(at: vec2<f32>) -> f32 {
    return taps_on(square_of(at));
}

fn hash(cell: vec2<f32>) -> vec3<f32> {
    let p = fract(vec3<f32>(cell.xyx) * vec3<f32>(0.1031, 0.1030, 0.0973));
    let q = p + dot(p, p.yzx + 33.33);
    return fract((q.xxy + q.yzz) * q.zyx);
}

fn slope(cell: vec2<f32>, off: vec2<f32>) -> f32 {
    return dot(hash(cell).xy * 2.0 - 1.0, off);
}

// Smooth noise around zero.
fn noise(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    let f = p - cell;
    let s = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let one = vec2<f32>(1.0, 0.0);
    return mix(
        mix(slope(cell, f), slope(cell + one, f - one), s.x),
        mix(slope(cell + one.yx, f - one.yx), slope(cell + one.xx, f - one.xx), s.x),
        s.y,
    );
}

// The slope of `noise` along x and y, then its value.
fn noise_slope(p: vec2<f32>) -> vec3<f32> {
    let cell = floor(p);
    let f = p - cell;
    let s = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let ds = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    let one = vec2<f32>(1.0, 0.0);
    let ga = hash(cell).xy * 2.0 - 1.0;
    let gb = hash(cell + one).xy * 2.0 - 1.0;
    let gc = hash(cell + one.yx).xy * 2.0 - 1.0;
    let gd = hash(cell + one.xx).xy * 2.0 - 1.0;
    let a = dot(ga, f);
    let b = dot(gb, f - one);
    let c = dot(gc, f - one.yx);
    let d = dot(gd, f - one.xx);
    let k = a - b - c + d;
    let way = mix(mix(ga, gb, s.x), mix(gc, gd, s.x), s.y)
        + ds * vec2<f32>(b - a + k * s.y, c - a + k * s.x);
    return vec3<f32>(way, mix(mix(a, b, s.x), mix(c, d, s.x), s.y));
}

// One depth of falling flakes, `cells` to a length. The pattern repeats after `turns` cells, so a
// turn of the drift closes the loop.
fn flakes(p: vec2<f32>, cells: f32, turns: f32, size: f32, drift: f32) -> f32 {
    let q = p * cells + vec2<f32>(0.5 * sin(drift * 3.0 + p.y * 2.0 + cells), -drift / 6.2831853 * turns);
    let cell = floor(q);
    let lot = hash(vec2<f32>(cell.x + cells, cell.y - turns * floor(cell.y / turns)));
    if (lot.z > 0.42) {
        return 0.0;
    }
    let sway = 0.12 * sin(drift * (5.0 + floor(lot.x * 7.0)) + lot.y * 6.28);
    let away = q - cell - vec2<f32>(0.25 + 0.5 * lot.x + sway, 0.25 + 0.5 * lot.y);
    let r = size * (0.45 + 1.3 * lot.z);
    let d = length(away) / r;
    return (0.35 + 1.5 * lot.z) * (smoothstep(1.0, 0.15, d) + 0.10 * smoothstep(2.4, 0.6, d));
}

fn turned(angle: f32) -> vec2<f32> {
    return vec2<f32>(cos(angle), sin(angle));
}

fn squared(x: f32) -> f32 {
    return x * x;
}

fn luma(colour: vec3<f32>) -> f32 {
    return dot(colour, vec3<f32>(0.299, 0.587, 0.114));
}

// Keeps bright light from clipping to flat white.
fn exposed(light: vec3<f32>) -> vec3<f32> {
    let x = max(light, vec3<f32>(0.0));
    return pow((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(1.0 / 2.2));
}

@fragment
fn effect_fs(input: VertexOutput) -> @location(0) vec4<f32> {
    let size = max(input_size(), vec2<f32>(1.0));
    let scale = size / min(size.x, size.y);
    let place = Place(
        input.uv,
        input.uv * scale,
        scale,
        u[0].y,
        u[0].z,
        u[0].w,
        u[0].x,
        swell(input.uv, scale),
        vec3<f32>((u[1].xy - input.uv) * scale, u[1].z),
    );
    // One bit of ordered noise hides the steps of a dark gradient.
    let grain = fract(52.9829189 * fract(dot(input.uv * size, vec2<f32>(0.06711056, 0.00583715))));
    return vec4<f32>(surface(place) + (grain - 0.5) / 255.0, 1.0);
}
