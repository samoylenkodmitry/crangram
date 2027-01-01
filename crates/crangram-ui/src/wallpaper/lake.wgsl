// A mountain lake at dusk, and on a misty morning by day. A ring runs over the water and breaks what
// it mirrors. The input is what `lake_still.wgsl` drew.

// Noise between four corners in the rows `rows` and the columns from `column` on, at `f` between them:
// its slope along x and y, then its value. The water asks for it many times, so it computes the lots
// of all corners at once.
fn quick_noise(column: f32, rows: vec2<f32>, f: vec2<f32>) -> vec3<f32> {
    let across = vec2<u32>(vec2<i32>(vec2<f32>(column, column + 1.0))) * 1597334673u;
    let along = vec2<u32>(vec2<i32>(rows)) * 3812015801u;
    let lot = (across.xyxy ^ along.xxyy) * 2654435769u;
    let gx = vec4<f32>(lot >> vec4<u32>(16u)) / 32768.0 - 1.0;
    let gy = vec4<f32>((lot * 1103515245u) >> vec4<u32>(16u)) / 32768.0 - 1.0;
    let off = f - 1.0;
    let corners = gx * vec4<f32>(f.x, off.x, f.x, off.x) + gy * vec4<f32>(f.yy, off.yy);
    let s = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let ds = 30.0 * f * f * off * off;
    let ends = mix(corners.xz, corners.yw, s.x);
    let sides = mix(corners.xy, corners.zw, s.y);
    let way = mix(mix(vec2<f32>(gx.x, gy.x), vec2<f32>(gx.y, gy.y), s.x), mix(vec2<f32>(gx.z, gy.z), vec2<f32>(gx.w, gy.w), s.x), s.y);
    return vec3<f32>(way + ds * vec2<f32>(sides.y - sides.x, ends.y - ends.x), mix(ends.x, ends.y, s.y));
}

fn soft(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    return quick_noise(cell.x, vec2<f32>(cell.y, cell.y + 1.0), p - cell).z;
}

fn sky(q: vec2<f32>, day: f32) -> vec3<f32> {
    let up = clamp(q.y / SKY_ROOM, 0.0, 1.2);
    let zenith = dusk_or_day(vec3<f32>(0.0008, 0.0230, 0.0640), vec3<f32>(0.40, 0.58, 0.80), day);
    let middle = dusk_or_day(vec3<f32>(0.0120, 0.0580, 0.1300), vec3<f32>(0.66, 0.77, 0.88), day);
    let low = dusk_or_day(vec3<f32>(0.0460, 0.0880, 0.1560), vec3<f32>(0.96, 0.90, 0.84), day);
    var colour = mix(low, middle, smoothstep(0.0, 0.48, up));
    colour = mix(colour, zenith, smoothstep(0.36, 1.0, up));
    let to_sun = (q - SUN - vec2<f32>(0.12, 0.06)) * vec2<f32>(0.9, 1.7);
    let near = exp2(-dot(to_sun, to_sun) * 15.0);
    return colour + dusk_or_day(vec3<f32>(0.420, 0.120, 0.060), vec3<f32>(0.22, 0.14, 0.05), day) * near;
}

fn clouds(q: vec2<f32>, day: f32, drift: f32) -> vec4<f32> {
    let slow = 0.05 * turned(drift);
    let p = q * vec2<f32>(1.9, 6.4) + slow + vec2<f32>(4.7, 1.3);
    let bend = vec2<f32>(soft(p * 0.8 + 3.0), soft(p * 0.8 + 11.0));
    let a = soft(p + bend * 0.9);
    let b = soft(p * 2.3 + bend * 1.6 + 5.0 - slow * 2.0);
    let c = soft(p * 5.1 + bend * 2.2 + 9.0);
    let thick = a + 0.50 * b + 0.24 * c;
    let cover = smoothstep(-0.02, 0.44, thick) * smoothstep(0.05, 0.22, q.y);
    // The low light catches the lower edge.
    let lit = smoothstep(0.50, 0.05, thick) * exp2(-squared(q.x - SUN.x - 0.12) * 9.0) * smoothstep(0.62, 0.12, q.y);
    let shade = dusk_or_day(vec3<f32>(0.0230, 0.0520, 0.1050), vec3<f32>(0.80, 0.86, 0.93), day);
    let edge = dusk_or_day(vec3<f32>(0.520, 0.150, 0.110), vec3<f32>(1.10, 1.00, 0.92), day);
    return vec4<f32>(mix(shade, edge, lit), cover * mix(0.80, 0.74, day));
}

// The still land and the bed at a place of the window, as `lake_still.wgsl` left them.
fn still_at(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(input_texture, input_sampler, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0);
}

// Lays the still land over `behind`.
fn with_still(behind: vec3<f32>, still: vec4<f32>) -> vec3<f32> {
    return mix(behind, unpacked(still.rgb / max(still.a, 0.004)), still.a);
}

fn above(place: Place, q: vec2<f32>, day: f32) -> vec3<f32> {
    var colour = sky(q, day);
    let star = hash(floor(q * 95.0) + 70.0);
    let twinkle = 0.6 + 0.4 * sin(place.drift * (5.0 + floor(star.y * 9.0)) + star.x * 6.28);
    colour += (1.0 - day) * step(0.982, star.z) * smoothstep(0.40, 0.05, length(fract(q * 95.0) - 0.5)) * twinkle * smoothstep(0.34, 0.62, q.y) * vec3<f32>(0.10, 0.12, 0.16);
    // The young moon.
    let to_moon = q - vec2<f32>(0.235, 0.475);
    let disc = smoothstep(0.0242, 0.0230, length(to_moon));
    let bite = smoothstep(0.0212, 0.0238, length(to_moon - vec2<f32>(-0.0100, 0.0068)));
    colour += vec3<f32>(0.055, 0.060, 0.085) * (1.0 - day) * exp2(-dot(to_moon, to_moon) * 420.0);
    colour = mix(colour, dusk_or_day(vec3<f32>(0.62, 0.58, 0.50), vec3<f32>(1.0, 1.0, 1.0), day), disc * bite * mix(1.0, 0.45, day));
    let veil = clouds(q, day, place.drift);
    colour = mix(colour, veil.rgb, veil.a);
    // Under the shore the picture holds the bed.
    let land = place.uv + place.wave.push * 0.006 / place.scale;
    let lowest = SHORE - 1.5 / max(input_size().y, 1.0);
    colour = with_still(colour, still_at(vec2<f32>(land.x, min(land.y, lowest))));
    // Mist lies on the water.
    let mist = dusk_or_day(vec3<f32>(0.020, 0.046, 0.070), vec3<f32>(0.90, 0.91, 0.90), day);
    let rolls = 0.65 + 0.35 * soft(vec2<f32>(q.x * 5.0, q.y * 24.0) + 0.3 * turned(place.drift));
    return mix(colour, mist, mix(0.30, 0.66, day) * exp2(-q.y * 46.0) * rolls);
}

// What the water shows of the sky and the land. Small ripples blur it from top to bottom.
fn mirrored(place: Place, q: vec2<f32>, unit: f32, day: f32) -> vec3<f32> {
    let uv = vec2<f32>(0.5 + q.x * unit / place.scale.x, SHORE - (q.y + 0.004) * unit / place.scale.y);
    let blur = vec2<f32>(0.0, 0.010 * unit / place.scale.y);
    let still = (still_at(uv) + still_at(uv - blur) + still_at(uv - 2.0 * blur)) / 3.0;
    return with_still(sky(q, day), still);
}

// The slope of noise that comes back after `turns` cells, so a turn of the drift closes the loop.
fn running(p: vec2<f32>, turns: f32, drift: f32) -> vec2<f32> {
    let q = p - vec2<f32>(0.0, drift / 6.2831853 * turns);
    let cell = floor(q);
    let rows = vec2<f32>(cell.y, cell.y + 1.0);
    return quick_noise(cell.x, rows - turns * floor(rows / turns), q - cell).xy;
}

// Ripples at a place on the water. `far` tells how much water one pixel holds.
fn ripples(at: vec2<f32>, far: f32, drift: f32) -> vec2<f32> {
    // The wind blows towards the eye, so the crests lie across the view.
    let long = at * vec2<f32>(0.20, 1.0);
    var slope = 0.45 * turned_by(running(turned_by(long, 0.24) * 5.0, 7.0, drift), -0.24) / (1.0 + squared(far * 5.0));
    slope += 0.50 * turned_by(running(turned_by(long, -0.30) * 17.0 + 3.7, 16.0, drift), 0.30) / (1.0 + squared(far * 17.0));
    slope += 0.24 * turned_by(running(turned_by(long, 0.17) * 52.0 + 8.1, 31.0, drift), -0.17) / (1.0 + squared(far * 52.0));
    slope += 0.10 * turned_by(running(turned_by(long, -0.09) * 150.0 + 5.3, 53.0, drift), 0.09) / (1.0 + squared(far * 150.0));
    return slope;
}

fn water(place: Place, x: f32, below: f32, unit: f32, day: f32) -> vec3<f32> {
    // A place far away lies close under the shore.
    let depth = far_water(below);
    let at = vec2<f32>(x * depth, depth);
    let far = depth * depth * 0.0032;
    let gust = 0.75 + 0.55 * soft(vec2<f32>(at.x * 0.35, at.y * 0.55) + 0.25 * turned(place.drift));
    var slope = ripples(at, far, place.drift) * gust * (0.85 + 0.20 * place.energy);
    slope += place.wave.push * vec2<f32>(1.0, 1.5) * 1.5;
    slope.y += place.surge * 1.6;

    // Low light mirrors on the water far away. Near the eye one looks through it.
    let rise = below / sqrt(1.30 + below * below);
    let mirror = 0.02 + 0.98 * pow(1.0 - clamp(rise - slope.y * 0.10, 0.0, 1.0), 5.0);
    let seen = vec2<f32>(x + slope.x * (0.012 + 0.055 * min(below * 3.0, 1.0)), abs(below * 1.02 + slope.y * (0.010 + 0.085 * min(below * 3.0, 1.0))));
    let image = mirrored(place, seen, unit, day);

    // The body of the water, and the bed under its near part.
    let deep = dusk_or_day(vec3<f32>(0.0004, 0.0270, 0.0440), vec3<f32>(0.26, 0.49, 0.56), day);
    let shallow = dusk_or_day(vec3<f32>(0.0008, 0.0430, 0.0490), vec3<f32>(0.40, 0.66, 0.64), day);
    var body = mix(deep, shallow, smoothstep(0.15, 1.45, below) * (0.7 + 0.3 * gust));
    let clear = smoothstep(1.20, 1.62, below + 0.30 * abs(x));
    if (clear > 0.0) {
        // The slope of the water moves the stone one sees.
        let moved = 0.055 * slope / (BED_STONES * depth) * vec2<f32>(1.0, -0.52 / depth);
        let bed = still_at(place.uv + moved * unit / place.scale);
        let web = pow(clamp(1.0 - 0.9 * abs(slope.x + 0.6 * slope.y), 0.0, 1.0), 6.0);
        let stony = unpacked(bed.rgb) * (0.62 + 1.70 * web);
        body = mix(body, stony, clear * mix(0.74, 0.62, day) * bed.a);
    }
    var colour = mix(body, image, mirror * mix(0.62, 1.0, day));
    // Every ripple leans towards the sky or away.
    let lean = clamp(slope.y * 0.5, -0.6, 1.0);
    colour *= 1.0 + mix(0.72, 0.20, day) * lean;
    // Near the eye the long waves show the sky on one side and the deep on the other.
    let broad = running(turned_by(at * vec2<f32>(0.42, 1.0), 0.16) * 8.0 + 2.3, 11.0, place.drift).y;
    let swell = clamp(broad + 0.30 * slope.y, -1.0, 1.0) * smoothstep(0.10, 0.75, below);
    colour *= 1.0 + mix(0.55, 0.06, day) * swell;
    colour += dusk_or_day(vec3<f32>(0.004, 0.022, 0.036), vec3<f32>(0.06, 0.06, 0.05), day) * squared(max(swell, 0.0));
    colour += dusk_or_day(vec3<f32>(0.0040, 0.0240, 0.0380), vec3<f32>(0.05, 0.05, 0.04), day) * max(lean, 0.0) * exp2(-below * 0.8);

    // The last light and the lamps of the cabin run towards the eye in broken lines.
    let steep = clamp(0.5 + 0.62 * slope.y, 0.0, 1.0);
    let facet = steep * steep * steep * steep;
    let sun_line = (x + slope.x * 0.034 - SUN.x) / (0.030 + 0.014 * below);
    let sun_path = exp2(-sun_line * sun_line * 1.4) * exp2(-below * 1.9);
    // The far light has the colour of the peak, the near one that of a flame.
    let gold = dusk_or_day(mix(vec3<f32>(1.90, 0.470, 0.150), vec3<f32>(1.70, 0.640, 0.110), smoothstep(0.1, 0.8, below)), vec3<f32>(0.42, 0.36, 0.26), day);
    colour += gold * sun_path * (0.05 + 1.60 * facet);
    let lamp_line = (x + slope.x * 0.030 - CABIN.x) / (0.030 + 0.014 * below);
    let lamp_path = exp2(-lamp_line * lamp_line * 1.6) * exp2(-below * 4.6);
    colour += dusk_or_day(vec3<f32>(1.70, 0.520, 0.045), vec3<f32>(0.10, 0.07, 0.04), day) * lamp_path * (0.12 + 0.95 * facet);

    // A ring lifts the light of the sky, and a finger brings a light of its own.
    let sky_shine = dusk_or_day(vec3<f32>(0.060, 0.110, 0.150), vec3<f32>(0.30, 0.30, 0.28), day);
    colour += sky_shine * max(place.wave.light, 0.0) * 0.55;
    let to_lamp = place.lamp.xy;
    colour += dusk_or_day(vec3<f32>(0.050, 0.125, 0.140), vec3<f32>(0.22, 0.24, 0.20), day) * place.lamp.z * exp2(-dot(to_lamp, to_lamp) * 18.0) * (0.22 + 0.95 * facet);
    return colour;
}

// The view leans to a finger, the near water more than the far peaks. The scene is drawn a little
// larger than the window, so no edge of it comes into sight.
const LEAN_ROOM: f32 = 0.024;

fn leaned(seen: Place) -> Place {
    var place = seen;
    let finger = seen.uv + seen.lamp.xy / seen.scale - 0.5;
    let near = mix(0.35, 1.0, smoothstep(0.1, 1.0, seen.uv.y));
    place.uv = 0.5 + (seen.uv - 0.5) * (1.0 - LEAN_ROOM) - finger * (LEAN_ROOM * near * min(seen.lamp.z * 1.6, 1.0));
    place.at = place.uv * seen.scale;
    return place;
}

fn surface(seen: Place) -> vec3<f32> {
    let place = leaned(seen);
    let day = place.day;
    let unit = scene_unit(place.scale);
    let x = (place.at.x - 0.5 * place.scale.x) / unit;
    let up = (SHORE * place.scale.y - place.at.y) / unit;
    var colour: vec3<f32>;
    if (up > 0.0) {
        colour = above(place, vec2<f32>(x, up), day);
        let shine = dusk_or_day(vec3<f32>(0.050, 0.070, 0.100), vec3<f32>(0.10, 0.10, 0.08), day);
        colour += shine * place.lamp.z * exp2(-dot(place.lamp.xy, place.lamp.xy) * 14.0);
    } else {
        colour = water(place, x, -up, unit, day);
        // The dark line where the water meets the shore.
        colour *= 1.0 - mix(0.55, 0.12, day) * exp2(up * 170.0);
    }
    return exposed(colour);
}
