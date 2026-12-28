// Two curved caustics on a deep ocean field. Soft bloom survives glass blur cleanly.
fn caustic(d: f32, spread: f32, light: f32) -> vec3<f32> {
    let q = d / spread;
    let rim = exp2(-abs(q) * 145.0);
    let crest = exp2(-abs(q - 0.016) * 56.0);
    let haze = exp2(-abs(q + 0.038) * 11.5);
    let bloom = exp2(-abs(q) * 3.8);
    return light * (vec3<f32>(0.42, 0.88, 1.0) * rim * 0.78
        + vec3<f32>(0.03, 0.44, 0.88) * crest
        + vec3<f32>(0.00, 0.34, 0.68) * haze
        + vec3<f32>(0.00, 0.068, 0.21) * bloom);
}

@fragment
fn effect_fs(input: VertexOutput) -> @location(0) vec4<f32> {
    let uv = input.uv;
    let x = uv.x;
    let y = uv.y;
    let aspect = input_size().x / max(input_size().y, 1.0);
    let t = y + x * 0.32 + sin(5.7 * x + 0.2) * 0.022;
    let edge = 0.255 + 0.10 * x - 0.11 * x * x;
    let lower = y - 0.948 + x * 0.60 + 0.074 * sin(5.9 * x + 0.7);
    let beam = 1.0 - smoothstep(0.0, 0.42, abs(x - 0.86));
    let width = clamp(aspect * 1.6, 0.72, 1.2);
    let water = caustic(t - edge, width, 0.40 + 0.96 * beam)
        + caustic(lower, width, 0.90 - 0.65 * sin(x * 3.4))
        + caustic(t - 0.225 + 0.13 * x, width * 0.72, beam * 0.72)
        + caustic(lower - 0.075 - 0.17 * x, width * 0.76, 0.70 * (1.0 - x));
    let falloff = 1.0 - distance(uv, vec2<f32>(0.52, 0.46));
    let night = vec3<f32>(0.002, 0.024, 0.076) + vec3<f32>(0.012, 0.040, 0.082) * falloff;
    let day_base = vec3<f32>(0.80, 0.91, 0.99) + vec3<f32>(0.10, 0.055, 0.01) * falloff;
    let day = clamp(
        day_base + water * vec3<f32>(-0.22, 0.04, 0.22) + vec3<f32>(0.02, 0.06, 0.11) * water.b,
        vec3<f32>(0.0),
        vec3<f32>(1.0),
    );
    let sky = mix(night + water, day, u[0].x);
    return vec4<f32>(sky, 1.0);
}
