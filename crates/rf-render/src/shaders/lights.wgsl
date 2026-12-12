// The map's lights, each drawn as the inside of a box around its reach and
// added to the lit G-buffer (after common.wgsl, lighting.wgsl and
// deferred.wgsl): the C# RedForge's point, spot and capsule light passes,
// with the nearest lights' shadows. And their coronas, over the finished
// image.

struct Light {
    // xyz: position, w: range
    position: vec4<f32>,
    // rgb: colour, w: its falloff curve's k (0 for the physical one)
    colour: vec4<f32>,
    // xyz: direction, w: kind (0 point, 1 spot, 2 capsule)
    direction: vec4<f32>,
    // x, y: the spot's inner and outer half angles, z: the capsule's half
    // length, w: its shadow maps' slot + 1 (0 for none)
    shape: vec4<f32>,
    // x: its corona's radius in metres (0 for none), y: the corona's
    // intensity, z: its falloff's bias
    corona: vec4<f32>,
};

@group(2) @binding(0) var<storage, read> lights: array<Light>;
@group(2) @binding(1) var t_light_shadows: texture_depth_2d_array;
@group(2) @binding(2) var s_light_shadows: sampler_comparison;
// Each slot's six faces: from the light (world minus its position) to the
// face's clip space.
@group(2) @binding(3) var<storage, read> light_shadow_faces: array<mat4x4<f32>>;

// The game's two falloffs (its forward shaders' local lights). With k 0, the
// physical one: an inverse square, of the distance plus a little, faded out
// smoothly to 0 at the range by (1 - (d / range)⁴)². Otherwise its curve,
// 1 at the light: x / ((1 - k) x + k), x going from 1 there to 0 at the
// range. (The C# RedForge faded an inverse square by the falloff exponent,
// which for a street lamp's 256 is a hard edge.)
fn attenuation(d: f32, l: Light) -> f32 {
    let range = l.position.w;
    let k = l.colour.w;
    if k > 0.0 {
        let x = saturate(1.0 - (d * d + l.corona.z) / (range * range));
        return x / max((1.0 - k) * x + k, 0.01);
    }
    let x = d / range;
    let window = saturate(1.0 - x * x * x * x);
    return window * window / (d * d + LIGHT_SIZE);
}

// What the physical falloff adds to the squared distance, so a surface
// touching a light isn't lit without limit.
const LIGHT_SIZE: f32 = 0.05;

// The nearest point of a segment to a point, from that point.
fn to_segment(p: vec3<f32>, a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
    let ab = b - a;
    let t = saturate(dot(p - a, ab) / max(dot(ab, ab), 1e-8));
    return a + ab * t - p;
}

// Light `index` at a point of a surface (normal `n`): the direction to the
// light (xyz) and how much of it gets there (w; 0 out of its reach, cone or
// in its shadow).
fn incoming(index: u32, world: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
    let l = lights[index];
    let kind = u32(l.direction.w);
    var to_light = l.position.xyz - world;
    if kind == 2u {
        let half = l.direction.xyz * l.shape.z;
        to_light = to_segment(world, l.position.xyz - half, l.position.xyz + half);
    }
    let d = length(to_light);
    if d >= l.position.w {
        return vec4<f32>(0.0);
    }
    let ldir = to_light / max(d, 1e-5);
    var amount = attenuation(d, l);
    if kind == 1u {
        let angle = acos(clamp(-dot(ldir, l.direction.xyz), -1.0, 1.0));
        amount *= saturate(1.0 - (angle - l.shape.x) / max(l.shape.y - l.shape.x, 1e-4));
    }
    let slot = u32(l.shape.w);
    if slot > 0u && amount > 0.0 {
        amount *= light_shadow(slot - 1u, world - l.position.xyz, n);
    }
    return vec4<f32>(ldir, amount);
}

// Each face of a light's shadow cube is this many texels square
// (light_shadows.rs's LIGHT_SHADOW_SIZE).
const LIGHT_SHADOW_SIZE: f32 = 512.0;

// How much of a light its shadow maps let reach a point (`from_light`, from
// the light, with its normal `n`): looked up on the cube face it's on, over
// four taps a texel apart.
fn light_shadow(slot: u32, from_light: vec3<f32>, n: vec3<f32>) -> f32 {
    // Off the surface by about a texel there, so it doesn't shadow itself.
    let texel = 2.0 * length(from_light) / LIGHT_SHADOW_SIZE;
    let p = from_light + n * texel * 1.5;
    let a = abs(p);
    var face: u32;
    if a.x >= a.y && a.x >= a.z {
        face = select(1u, 0u, p.x > 0.0);
    } else if a.y >= a.z {
        face = select(3u, 2u, p.y > 0.0);
    } else {
        face = select(5u, 4u, p.z > 0.0);
    }
    let layer = slot * 6u + face;
    let clip = light_shadow_faces[layer] * vec4<f32>(p, 1.0);
    let ndc = clip.xyz / clip.w;
    let uv = ndc.xy * vec2<f32>(0.5, -0.5) + 0.5;
    let step = 1.0 / LIGHT_SHADOW_SIZE;
    var lit = 0.0;
    for (var i = 0u; i < 4u; i++) {
        let o = (vec2<f32>(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0) * step;
        lit += textureSampleCompareLevel(t_light_shadows, s_light_shadows, uv + o, layer, ndc.z);
    }
    return lit * 0.25;
}

struct LightOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) index: u32,
};

// A unit cube's 12 triangles, each wound anticlockwise seen from outside.
const CUBE: array<vec3<f32>, 36> = array<vec3<f32>, 36>(
    vec3(-1., -1., 1.), vec3(1., -1., 1.), vec3(1., 1., 1.), vec3(-1., -1., 1.), vec3(1., 1., 1.), vec3(-1., 1., 1.),
    vec3(1., -1., -1.), vec3(-1., -1., -1.), vec3(-1., 1., -1.), vec3(1., -1., -1.), vec3(-1., 1., -1.), vec3(1., 1., -1.),
    vec3(1., -1., 1.), vec3(1., -1., -1.), vec3(1., 1., -1.), vec3(1., -1., 1.), vec3(1., 1., -1.), vec3(1., 1., 1.),
    vec3(-1., -1., -1.), vec3(-1., -1., 1.), vec3(-1., 1., 1.), vec3(-1., -1., -1.), vec3(-1., 1., 1.), vec3(-1., 1., -1.),
    vec3(-1., 1., 1.), vec3(1., 1., 1.), vec3(1., 1., -1.), vec3(-1., 1., 1.), vec3(1., 1., -1.), vec3(-1., 1., -1.),
    vec3(-1., -1., -1.), vec3(1., -1., -1.), vec3(1., -1., 1.), vec3(-1., -1., -1.), vec3(1., -1., 1.), vec3(-1., -1., 1.),
);

@vertex
fn vs_light(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> LightOut {
    let l = lights[i];
    let reach = l.position.w + l.shape.z;
    let world = l.position.xyz + CUBE[v] * reach;
    return LightOut(frame.view_proj * vec4<f32>(world, 1.0), i);
}

@fragment
fn fs_light(f: LightOut) -> @location(0) vec4<f32> {
    let px = vec2<i32>(f.clip.xy);
    let depth = textureLoad(t_depth, px, 0);
    if depth == 0.0 {
        discard;
    }
    let world = world_at(f.clip.xy, depth);
    let n = normalize(textureLoad(g_normal, px, 0).xyz);
    let light = incoming(f.index, world, n);
    if light.w <= 0.0 {
        discard;
    }
    let albedo = textureLoad(g_albedo, px, 0);
    let params = textureLoad(g_params, px, 0);
    let s = Surface(albedo.rgb, n, params.r, params.g, 1.0, params.a, params.b);
    let v = normalize(frame.camera_pos.xyz - world);
    return vec4<f32>(direct_light(s, v, light.xyz, lights[f.index].colour.rgb * light.w), 0.0);
}

// Coronas: a glow facing the eye at each light that has one, added over the
// image where it isn't hidden, drawn a little towards the eye so the lamp
// around the light doesn't hide it.

struct CoronaOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) at: vec2<f32>,
    @location(1) @interpolate(flat) colour: vec3<f32>,
};

const QUAD: array<vec2<f32>, 6> = array<vec2<f32>, 6>(
    vec2(-1., -1.), vec2(1., -1.), vec2(1., 1.), vec2(-1., -1.), vec2(1., 1.), vec2(-1., 1.),
);

// How far towards the eye a corona is drawn, in metres (the game's lights'
// "coronaZBias").
const CORONA_BIAS: f32 = 0.1;

@vertex
fn vs_corona(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> CoronaOut {
    let l = lights[i];
    let corner = QUAD[v];
    let to_eye = frame.camera_pos.xyz - l.position.xyz;
    let dist = length(to_eye);
    let centre = l.position.xyz + to_eye / max(dist, 1e-4) * min(CORONA_BIAS, dist * 0.5);
    let right = vec3<f32>(frame.view[0].x, frame.view[1].x, frame.view[2].x);
    let up = vec3<f32>(frame.view[0].y, frame.view[1].y, frame.view[2].y);
    let world = centre + (right * corner.x + up * corner.y) * l.corona.x;
    var clip = frame.view_proj * vec4<f32>(world, 1.0);
    // None for a light without one.
    if l.corona.x <= 0.0 || l.corona.y <= 0.0 {
        clip = vec4<f32>(0.0);
    }
    return CoronaOut(clip, corner, l.colour.rgb * l.corona.y);
}

@fragment
fn fs_corona(f: CoronaOut) -> @location(0) vec4<f32> {
    let glow = saturate(1.0 - dot(f.at, f.at));
    return vec4<f32>(f.colour * glow * glow, 0.0);
}
