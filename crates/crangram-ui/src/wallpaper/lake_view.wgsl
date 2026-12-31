// The view over the lake, for the shader that draws the still land and the one that moves the water.
//
// The scene has its own lengths: `x` runs from the middle of the window and `y` up from the far shore.
// A window that is wide for its height shows more of the shore and nothing larger.
const SHORE: f32 = 0.30;
const SKY_ROOM: f32 = 0.65;
// The place of the light that is about to set, and of the cabin.
const SUN: vec2<f32> = vec2<f32>(0.285, 0.045);
const CABIN: vec2<f32> = vec2<f32>(-0.270, 0.022);
const CABIN_SIZE: f32 = 1.55;
// The light of the still land goes through eight bits. This curve leaves the dark places most of them.
const BRIGHTEST: f32 = 1.5;
// How many stones lie on a length of the bed.
const BED_STONES: vec2<f32> = vec2<f32>(13.0, 30.0);

fn packed(light: vec3<f32>) -> vec3<f32> {
    return pow(clamp(light / BRIGHTEST, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 3.0));
}

fn unpacked(code: vec3<f32>) -> vec3<f32> {
    return code * code * code * BRIGHTEST;
}

// The size of a length of the scene in a window of `scale`.
fn scene_unit(scale: vec2<f32>) -> f32 {
    return min(1.0, SHORE * scale.y / SKY_ROOM);
}

// How far away the water at `below` under the shore lies. The eye stands above it.
fn far_water(below: f32) -> f32 {
    return 0.52 / (below + 0.012);
}

fn dusk_or_day(dusk: vec3<f32>, noon: vec3<f32>, day: f32) -> vec3<f32> {
    return mix(dusk, noon, day);
}

fn turned_by(p: vec2<f32>, angle: f32) -> vec2<f32> {
    let way = turned(angle);
    return vec2<f32>(p.x * way.x - p.y * way.y, p.x * way.y + p.y * way.x);
}
