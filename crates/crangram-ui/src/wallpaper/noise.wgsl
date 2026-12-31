// Noise, turns and light, for every shader of a wallpaper.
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
