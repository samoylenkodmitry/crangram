// Light on slow water. Two long caustics cross a deep field. Everything here moves with the
// uniforms that `tide.rs` writes:
//   u[0]     day mix, drift angle, energy, surge
//   u[1]     pointer light: position, strength; w is free
//   u[2..5]  rings: centre, front radius, strength
// Positions are fractions of the wallpaper. Lengths are fractions of its shorter side.
const RINGS: i32 = 3;

struct Swell {
    push: vec2<f32>,
    light: f32,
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

// `d` is the distance from the crest. `hue` leans the bloom from blue to violet and the rim from
// cyan to sea green.
fn caustic(d: f32, spread: f32, light: f32, hue: f32) -> vec3<f32> {
    let q = d / spread;
    let rim = exp2(-abs(q) * 145.0);
    let crest = exp2(-abs(q - 0.016) * 56.0);
    let haze = exp2(-abs(q + 0.038) * 11.5);
    let bloom = exp2(-abs(q) * 3.8);
    return light * (mix(vec3<f32>(0.44, 0.84, 1.0), vec3<f32>(0.40, 0.95, 0.96), hue) * rim * 0.78
        + mix(vec3<f32>(0.04, 0.40, 0.92), vec3<f32>(0.02, 0.47, 0.84), hue) * crest
        + mix(vec3<f32>(0.00, 0.30, 0.70), vec3<f32>(0.15, 0.20, 0.76), hue) * haze
        + mix(vec3<f32>(0.00, 0.058, 0.215), vec3<f32>(0.072, 0.036, 0.245), hue) * bloom);
}

fn hash(cell: vec2<f32>) -> vec3<f32> {
    let p = fract(vec3<f32>(cell.xyx) * vec3<f32>(0.1031, 0.1030, 0.0973));
    let q = p + dot(p, p.yzx + 33.33);
    return fract((q.xxy + q.yzz) * q.zyx);
}

// Plankton: one faint spark in some cells of a drifting grid.
fn motes(at: vec2<f32>, drift: f32) -> f32 {
    let grid = at * 5.5 + vec2<f32>(0.35 * sin(drift), 0.6 * cos(drift));
    let cell = floor(grid);
    let seed = hash(cell);
    let centre = vec2<f32>(0.25) + 0.5 * seed.xy;
    let d = length(fract(grid) - centre);
    let blink = 0.5 + 0.5 * sin(6.2831853 * seed.z + drift * (3.0 + floor(seed.x * 5.0)));
    return step(0.42, seed.z) * blink * blink * (exp2(-d * 90.0) + 0.16 * exp2(-d * 22.0));
}

@fragment
fn effect_fs(input: VertexOutput) -> @location(0) vec4<f32> {
    let size = max(input_size(), vec2<f32>(1.0));
    let scale = size / min(size.x, size.y);
    let drift = u[0].y;
    let energy = u[0].z;

    let wave = swell(input.uv, scale);
    let sway = vec2<f32>(
        0.016 * sin(3.1 * input.uv.y + 2.0 * drift),
        0.015 * sin(4.3 * input.uv.x - 3.0 * drift + 1.3) + 0.010 * sin(2.0 * drift) + u[0].w,
    );
    let uv = input.uv + sway + wave.push * 0.062 / scale;
    let x = uv.x;
    let y = uv.y;

    let aspect = size.x / size.y;
    let t = y + x * 0.32 + sin(5.7 * x + 0.2 + drift) * 0.022;
    let edge = 0.255 + 0.10 * x - 0.11 * x * x + 0.014 * sin(drift * 2.0 + 2.0 * x);
    let lower = y - 0.948 + x * 0.60 + 0.074 * sin(5.9 * x + 0.7 + 0.45 * sin(drift));
    let beam = 1.0 - smoothstep(0.0, 0.42, abs(x - 0.86 + 0.10 * sin(drift)));
    let width = clamp(aspect * 1.6, 0.72, 1.2);

    // A bright glint runs along each crest.
    let first = exp2(-6.0 + 6.0 * cos(3.0 * x - 4.0 * drift));
    let second = exp2(-6.0 + 6.0 * cos(3.4 * x + 3.0 * drift + 2.2));
    let hue = 0.5 + 0.5 * sin(2.4 * x + 1.7 * y + 2.0 * drift - 1.2);
    let glow_at = (input.uv - u[1].xy) * scale;
    let glow = u[1].z * exp2(-dot(glow_at, glow_at) * 14.0);
    let lift = 1.0 + 0.28 * energy + 0.95 * glow + 1.35 * wave.light;

    let water = lift * (
        caustic(t - edge, width, 0.40 + 0.96 * beam + 0.55 * first, hue)
        + caustic(lower, width, 0.90 - 0.65 * sin(x * 3.4) + 0.60 * second, 1.0 - hue)
        + caustic(t - 0.225 + 0.13 * x, width * 0.72, beam * 0.72, hue)
        + caustic(lower - 0.075 - 0.17 * x, width * 0.76, 0.70 * (1.0 - x), hue)
    ) + vec3<f32>(0.004, 0.055, 0.115) * glow + vec3<f32>(0.030, 0.150, 0.270) * wave.light;

    let falloff = 1.0 - distance(input.uv, vec2<f32>(0.52, 0.46));
    let spark = motes(input.uv * scale, drift) * (0.55 + 1.6 * glow + 1.4 * abs(wave.light));
    let night = vec3<f32>(0.002, 0.024, 0.076)
        + vec3<f32>(0.012, 0.040, 0.082) * falloff
        + vec3<f32>(0.22, 0.62, 0.78) * spark;

    // By day the same crests are sunlight on a shallow sea floor.
    let shallow = mix(vec3<f32>(0.60, 0.82, 0.955), vec3<f32>(0.80, 0.925, 0.985), falloff);
    let sun = water.g * 0.62 + water.b * 0.22;
    let day = shallow + vec3<f32>(0.10, 0.07, 0.03) * wave.light
        - vec3<f32>(0.24, 0.085, 0.015) * smoothstep(0.02, 0.38, water.b)
        + vec3<f32>(0.62, 0.36, 0.20) * smoothstep(0.42, 1.25, sun)
        + vec3<f32>(0.10, 0.06, 0.02) * spark;

    // One bit of ordered noise hides the steps of the dark gradient.
    let grain = fract(52.9829189 * fract(dot(input.uv * size, vec2<f32>(0.06711056, 0.00583715))));
    let sky = mix(night + water, clamp(day, vec3<f32>(0.0), vec3<f32>(1.0)), u[0].x);
    return vec4<f32>(sky + (grain - 0.5) / 255.0, 1.0);
}
