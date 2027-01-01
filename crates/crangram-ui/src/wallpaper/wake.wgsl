// Waves over a picture of the wallpaper. `wake.rs` writes the uniforms:
//   u[0]   points of the trail, softness of the material, shore or -1
//   u[1]   the part of the picture that the waves reach: left, top, right, bottom
//   u[2..] the points, the oldest first: position, age, height of the
//          wave now. A negative height starts a trail.
// Positions are parts of the shorter side.
//
// Every place of the trail sends out a ring. The rings of a fast finger add up to two long fronts, as
// behind a boat, and cancel each other everywhere else. A pixel asks each piece of the trail for the
// front that reaches it.
const LENGTH: f32 = 0.070;
// A wave reaches from here to there around its front, in lengths of the wave.
const BEFORE: f32 = 0.9;
const BEHIND: f32 = -4.0;

// The slope of the water.
fn waves(at: vec2<f32>, flat_by: f32) -> vec2<f32> {
    let lies = vec2<f32>(1.0, flat_by);
    var slope = vec2<f32>(0.0);
    var weight = 0.0001;
    let count = i32(u[0].x);
    for (var i = 0; i < count; i++) {
        let young = u[2 + i];
        let is_first = young.w < 0.0 || i == 0;
        // The end of a trail is a piece without a length.
        let old = select(u[2 + max(i - 1, 0)], young, is_first);
        let a = (old.xy - at) * lies;
        let way = (young.xy - old.xy) * lies;
        let long = max(length(way), 0.0001);
        let along = way / long;
        let foot = -dot(a, along);
        let off = abs(a.x * along.y - a.y * along.x);
        // The speed of the waves against that of the finger tells which place of the piece sent the
        // furthest front.
        let slow = SPEED * (old.z - young.z) / long;
        let root = foot - off * slow * inverseSqrt(max(1.0 - slow * slow, 0.0004));
        let s = clamp(root / long, 0.0, 1.0);
        let away = -(a + way * s);
        let age = mix(old.z, young.z, s);
        let reach = length(away);
        // A wave grows out of the touch and gets wider on its way.
        let q = (reach - SPEED * age) / (LENGTH * (0.55 + 0.75 * age));
        if (q > BEFORE || q < BEHIND) {
            continue;
        }
        // The next piece goes on with a front that passes the end of this one. A finger that stops
        // leaves no next piece, and the waves close around its last place.
        let is_last = i + 1 == count || u[min(3 + i, count + 1)].w < 0.0;
        let ends = is_first || (is_last && root > 0.0);
        let past = select((root - s * long) / (0.012 + 0.50 * off), 0.0, ends);
        let tail = exp2(select(-9.0 * q, 1.15, q < 0.0) * q - 1.4427 * past * past);
        let high = mix(abs(old.w), abs(young.w), s) * min(age * 14.0, 1.0) * tail;
        let w = high * high;
        slope += w * high * cos(6.2831853 * q) * away / max(reach, 0.012);
        weight += w;
    }
    return slope / weight;
}

@fragment
fn effect_fs(input: VertexOutput) -> @location(0) vec4<f32> {
    let size = max(input_size(), vec2<f32>(1.0));
    let scale = size / min(size.x, size.y);
    let at = input.uv * scale;
    let plain = textureSampleLevel(input_texture, input_sampler, input.uv, 0.0);
    if (any(at < u[1].xy) || any(at > u[1].zw)) {
        return plain;
    }
    let shore = u[0].z;
    var flat_by = 1.0;
    var soft = u[0].y;
    if (shore >= 0.0) {
        // Water that one sees from the side. It rises to the shore far away.
        let near = (input.uv.y - shore) / (1.0 - shore);
        if (near <= 0.0) {
            return plain;
        }
        flat_by = mix(2.9, 1.35, sqrt(near));
        soft *= smoothstep(0.0, 0.16, near);
    }
    let slope = waves(at, flat_by) * soft * 1.5;
    let moved = clamp(input.uv + slope * 0.040 / scale, vec2<f32>(0.0), vec2<f32>(1.0));
    let seen = textureSampleLevel(input_texture, input_sampler, moved, 0.0);
    // The side that turns to the sky is bright and the other one is dark. A bright picture has less
    // room for light.
    let lit = dot(slope, vec2<f32>(-0.34, -0.94));
    let bright = max(seen.r, max(seen.g, seen.b));
    let room = 1.0 - 0.72 * bright;
    let shine = max(lit, 0.0);
    let glint = smoothstep(0.24, 0.80, lit);
    var colour = seen.rgb * (1.0 + 0.90 * lit * room);
    colour += vec3<f32>(0.42, 0.66, 0.80) * room * (0.15 * shine + 0.30 * glint * shine);
    return vec4<f32>(clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0)) * seen.a, seen.a);
}
