// Two curved caustics on a deep blue field. The wider glow survives a glass blur.
fn caustic(d: f32, spread: f32, light: f32) -> vec3<f32> {
    let q = d / spread;
    let rim = exp2(-abs(q) * 228.0);
    let crest = exp2(-abs(q - 0.016) * 76.0);
    let haze = exp2(-abs(q + 0.038) * 13.0);
    let bloom = exp2(-abs(q) * 4.1);
    return light * (vec3<f32>(0.48,0.95,1.0) * rim
        + vec3<f32>(0.022,0.40,0.83) * crest
        + vec3<f32>(0.00,0.32,0.63) * haze
        + vec3<f32>(0.00,0.060,0.18) * bloom);
}

@fragment
fn effect_fs(input: VertexOutput) -> @location(0) vec4<f32> {
    let uv = input.uv;
    let x = uv.x;
    let y = uv.y;
    let aspect = input_size().x / max(input_size().y,1.0);
    let t = y + x * 0.32 + sin(5.7 * x + 0.2) * 0.022;
    let edge = 0.255 + 0.10 * x - 0.11 * x * x;
    let lower = y - 0.948 + x * 0.60 + 0.074 * sin(5.9 * x + 0.7);
    let beam = 1.0 - smoothstep(0.0,0.40,abs(x - 0.86));
    let width = clamp(aspect * 1.6, 0.72, 1.2);
    let water = caustic(t-edge,width,0.38 + 1.04*beam)
        + caustic(lower,width,0.92 - 0.69*sin(x*3.4))
        + caustic(t-0.225+0.13*x,width*0.72,beam*0.74)
        + caustic(lower-0.075-0.17*x,width*0.76,0.72*(1.0-x));
    let falloff = 1.0 - distance(uv, vec2<f32>(0.52,0.46));
    let night = vec3<f32>(0.002,0.026,0.080) + vec3<f32>(0.012,0.038,0.076)*falloff;
    let day = vec3<f32>(0.76,0.89,0.99) + vec3<f32>(0.12,0.065,0.01)*falloff;
    let sky = mix(night+water, day + water*vec3<f32>(0.28,0.18,0.03)-water.b*vec3<f32>(0.2,0.09,0.0),u[0].x);
    return vec4<f32>(sky,1.0);
}
