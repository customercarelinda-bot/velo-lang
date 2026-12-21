// Right-handed world, +Y up. Both cameras use WebGPU's 0..1 depth.
struct Point {
    position_range: vec4f,
    color: vec4f,
}
struct Frame {
    view_projection: mat4x4f,
    unproject: mat4x4f,
    light_projection: mat4x4f,
    eye: vec4f,
    sun_shadows: vec4f,
    sunlight: vec4f,
    ambient: vec4f,
    fog_density: vec4f,
    top_panorama: vec4f,
    bottom: vec4f,
    points: array<Point, 8>,
}
@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var image: texture_2d<f32>;
@group(1) @binding(1) var linear_sampler: sampler;
@group(1) @binding(2) var<uniform> base_color: vec4f;
@group(2) @binding(0) var shadow_map: texture_depth_2d;
@group(2) @binding(1) var shadow_sampler: sampler_comparison;

struct Vertex {
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) m0: vec4f,
    @location(4) m1: vec4f,
    @location(5) m2: vec4f,
    @location(6) m3: vec4f,
    @location(7) n0: vec3f,
    @location(8) n1: vec3f,
    @location(9) n2: vec3f,
    @location(10) tint: vec4f,
    @location(11) grid: f32,
}
struct Surface {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) tint: vec4f,
    @location(4) grid: f32,
}
fn world_position(v: Vertex) -> vec4f {
    return mat4x4f(v.m0, v.m1, v.m2, v.m3) * vec4f(v.position, 1.);
}
@vertex fn vs_lit(v: Vertex) -> Surface {
    let w = world_position(v);
    let normal = mat3x3f(v.n0, v.n1, v.n2) * v.normal;
    return Surface(frame.view_projection * w, w.xyz, normal, v.uv, v.tint, v.grid);
}
struct Caster {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) alpha: f32,
}
@vertex fn vs_shadow(v: Vertex) -> Caster {
    return Caster(frame.light_projection * world_position(v), v.uv, v.tint.a);
}
@fragment fn fs_shadow(v: Caster) {
    // The light must respect the same cutout silhouette as the main pass.
    let opacity = textureSample(image, linear_sampler, v.uv).a * base_color.a * v.alpha;
    if opacity < 0.5 { discard; }
}
fn visibility(world: vec3f) -> f32 {
    if frame.sun_shadows.w == 0.0 { return 1.0; }
    let clip = frame.light_projection * vec4f(world, 1.0);
    let uv = clip.xy * vec2f(0.5, -0.5) + 0.5;
    let edge = max(abs(clip.x), abs(clip.y));
    if edge >= 1.0 || clip.z < 0.0 || clip.z > 1.0 { return 1.0; }
    let texel = 1.0 / vec2f(textureDimensions(shadow_map));
    var total = 0.0;
    for(var i = -1; i <= 1; i++) {
        for(var j = -1; j <= 1; j++) {
            total += textureSampleCompareLevel(shadow_map, shadow_sampler,
                uv + texel * vec2f(f32(i), f32(j)), clip.z - 0.00008);
        }
    }
    return mix(total / 9.0, 1.0, smoothstep(0.90, 1.0, edge));
}
fn line_mask(at: vec2f) -> f32 {
    let size = max(fwidth(at), vec2f(0.00001));
    let dist = abs(fract(at + 0.5) - 0.5) / size;
    let coverage = (vec2f(1.0) - smoothstep(vec2f(0.0), vec2f(1.15), dist))
                 * (vec2f(1.0) - smoothstep(vec2f(0.22), vec2f(0.7), size));
    return max(coverage.x, coverage.y);
}
fn lit(n: vec3f, view: vec3f, light: vec3f, albedo: vec3f) -> vec3f {
    let h = view + light;
    let facing = max(dot(n, light), 0.);
    let glint = pow(clamp(dot(n, h) * inverseSqrt(max(dot(h, h), 0.00001)), 0., 1.), 42.);
    return (albedo + vec3f(0.16 * glint)) * facing;
}
@fragment fn fs_lit(v: Surface) -> @location(0) vec4f {
    let material = textureSample(image, linear_sampler, v.uv) * base_color * v.tint;
    // Derivatives are evaluated before discard, in uniform control flow.
    let coord = v.world.xz / max(v.grid, 0.0001);
    let line = line_mask(coord);
    let major = line_mask(coord * 0.2);
    if material.a < 0.5 { discard; }
    var rgb = material.rgb;
    if v.grid > 0.0 {
        rgb = mix(rgb, vec3f(0.25, 0.65, 0.90), max(line * 0.42, major * 0.85));
    }
    let n = normalize(v.normal);
    let view = normalize(frame.eye.xyz - v.world);
    let sun = -frame.sun_shadows.xyz;
    var color = rgb * frame.ambient.rgb;
    if dot(n, sun) > 0.0 {
        color += lit(n, view, sun, rgb) * frame.sunlight.rgb * visibility(v.world);
    }
    for(var i = 0; i < 8; i++) {
        let point = frame.points[i];
        let delta = point.position_range.xyz - v.world;
        let d2 = dot(delta, delta);
        let r2 = point.position_range.w * point.position_range.w;
        if d2 < r2 {
            let falloff = 1.0 - d2 / r2;
            let l = delta * inverseSqrt(max(0.00001, d2));
            color += lit(n, view, l, rgb) * point.color.rgb * falloff * falloff;
        }
    }
    let dist = distance(frame.eye.xyz, v.world) * frame.fog_density.w;
    color = mix(frame.fog_density.rgb, color, exp(-dist * dist));
    return vec4f(color, 1.);
}

struct Sky {
    @builtin(position) clip: vec4f,
    @location(0) direction: vec3f,
}
@vertex fn vs_sky(@builtin(vertex_index) i: u32) -> Sky {
    let screen = array<vec2f, 3>(vec2f(-1., -1.),vec2f(3., -1.),vec2f(-1., 3.));
    let xy = screen[i];
    // Reconstruct rays at an interior depth, avoiding loss of precision at the far plane.
    let p = frame.unproject * vec4f(xy, 0.5, 1.);
    return Sky(vec4f(xy, 1., 1.), p.xyz);
}
@fragment fn fs_sky(in: Sky) -> @location(0) vec4f {
    let ray = normalize(in.direction);
    if frame.top_panorama.w != 0.0 {
        let azimuth = atan2(ray.z, ray.x);
        let uv = vec2f(azimuth / 6.28318530718 + 0.5, acos(clamp(ray.y, -1., 1.)) / 3.14159265359);
        return vec4f(textureSampleLevel(image, linear_sampler, uv, 0.).rgb, 1.);
    }
    let sun = clamp(-dot(frame.sun_shadows.xyz, ray), 0., 1.);
    let haze = 0.20 * pow(sun, 24.) + 0.55 * pow(sun, 220.) + smoothstep(0.9993, 0.9995, sun);
    let t = pow(clamp(ray.y * 1.1 + 0.10, 0., 1.), 0.57);
    let sky = mix(frame.bottom.rgb, frame.top_panorama.rgb, t) + frame.sunlight.rgb * haze;
    return vec4f(sky, 1.);
}
