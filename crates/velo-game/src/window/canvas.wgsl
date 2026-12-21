@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var linear_or_pixel: sampler;

struct Fragment {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) tint: vec4f,
    @location(2) @interpolate(flat) fx: vec4f,
    @location(3) @interpolate(flat) bounds: vec4f,
}

@vertex
fn vs(@builtin(vertex_index) i:u32, @location(0) origin:vec2f,
      @location(1) dx:vec2f, @location(2) dy:vec2f, @location(3) rect:vec4f,
      @location(4) tint:vec4f, @location(5) fx:vec4f) -> Fragment {
    // A 4-vertex strip. The last vertex collapses on triangles.
    let p = select(vec2f(f32(i & 1u), f32(i >> 1u)), vec2f(0.,1.), fx.z == 1. && i == 3u);
    let a = rect.xy;
    let b = a + rect.zw;
    let inset = 0.5 / vec2f(textureDimensions(atlas));
    return Fragment(vec4f(origin + dx*p.x + dy*p.y,0.,1.),mix(a,b,p),tint,fx,
                    vec4f(min(a,b)+inset,max(a,b)-inset));
}

fn sample_at(uv:vec2f) -> vec4f {
    return textureSampleLevel(atlas,linear_or_pixel,uv,0.);
}

fn bloom(uv:vec2f, bounds:vec4f) -> vec3f {
    var light = vec3f(0.);
    let pixel = 1. / vec2f(textureDimensions(atlas));
    // Threshold bright samples, with a narrow and a wide ring of taps.
    for (var i=0;i<8;i++) {
        let a = f32(i)*0.78539816;
        let d = vec2f(cos(a),sin(a))*pixel;
        let n = sample_at(clamp(uv+d*2.,bounds.xy,bounds.zw));
        let f = sample_at(clamp(uv+d*6.,bounds.xy,bounds.zw));
        light += max(n.rgb-0.42,vec3f(0.))*n.a + max(f.rgb-0.42,vec3f(0.))*f.a*0.5;
    }
    return light/12.;
}

// CUSTOM_EFFECT

@fragment
fn fs(v:Fragment) -> @location(0) vec4f {
    let amount = v.fx.x;
    let time = v.fx.y;
    var uv = v.uv;
    if MODE == 5u {
        uv.x += sin(uv.y*44. + time*5.) * 0.012 * amount;
    }
    let texel = sample_at(clamp(uv,v.bounds.xy,v.bounds.zw));
    var c = texel;
    if v.fx.w > 0. && c.a > 0. { c = vec4f(c.rgb/c.a,c.a); }
    c *= v.tint;
    if MODE == 1u {
        let glow = bloom(uv,v.bounds)*amount;
        let a = max(c.a,clamp(max(glow.r,max(glow.g,glow.b)),0.,1.));
        return vec4f(c.rgb*c.a+glow,a);
    }
    if MODE == 2u {
        c = vec4f(c.rgb * (1. - amount*(0.22+0.2*cos(v.position.y*3.14159265+1.57))),c.a);
    }
    if MODE == 3u {
        c = vec4f(mix(c.rgb,vec3f(dot(c.rgb,vec3f(0.2126,0.7152,0.0722))),amount),c.a);
    }
    if MODE == 4u { c = vec4f(mix(c.rgb,vec3f(1.),amount),c.a); }
    if MODE >= 6u { c = effect(uv,c,time,amount); }
    return vec4f(c.rgb*c.a,c.a);
}
