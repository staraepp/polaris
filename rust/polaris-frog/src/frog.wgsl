// Frogurt's shader: three.js's MeshPhysicalMaterial, written out.
//
// GGX specular with the correlated Smith visibility, Lambert diffuse, a clear coat, a velvet sheen
// (Charlie / Neubelt, with the energy compensation), image-based light from the baked room with
// Karis's analytic split-sum and multiple scattering, two directional lights and a hemisphere
// light, then Khronos's PBR Neutral tone mapping and sRGB. Written to match three.js's chunks
// (`lights_physical_pars_fragment`, `lights_fragment_*`, `tonemapping_pars_fragment`), so he looks
// as he does in the web component.

struct Globals {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    key_dir: vec4<f32>,
    key_col: vec4<f32>,
    rim_dir: vec4<f32>,
    rim_col: vec4<f32>,
    sky: vec4<f32>,
    ground: vec4<f32>,
    // x: environment intensity, y: tone-mapping exposure.
    misc: vec4<f32>,
};

struct Obj {
    model: mat4x4<f32>,
    nmat: mat4x4<f32>,
    // rgb: base colour (linear), a: opacity.
    base: vec4<f32>,
    // x: roughness, y: clear coat, z: clear coat roughness, w: sheen roughness.
    a: vec4<f32>,
    // rgb: sheen colour times strength, w: 1 when the vertex colour tints the base.
    sheen: vec4<f32>,
    // x: 1 for the unlit shadow.
    k: vec4<f32>,
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> objs: array<Obj>;
@group(0) @binding(2) var env: texture_2d_array<f32>;
@group(0) @binding(3) var env_sampler: sampler;

struct VIn {
    @builtin(instance_index) obj: u32,
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
};

struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) @interpolate(flat) obj: u32,
};

@vertex
fn vs_main(v: VIn) -> VOut {
    let o = objs[v.obj];
    let world = o.model * vec4<f32>(v.pos, 1.0);
    var out: VOut;
    out.clip = g.view_proj * world;
    out.world = world.xyz;
    out.normal = (o.nmat * vec4<f32>(v.normal, 0.0)).xyz;
    out.color = v.color;
    out.obj = v.obj;
    return out;
}

const PI: f32 = 3.14159265359;
const RECIPROCAL_PI: f32 = 0.31830988618;
const EPSILON: f32 = 1e-6;
const ROUGH_LEVELS: f32 = 6.0;
const DIFFUSE_LAYER: i32 = 7;

fn pow2(x: f32) -> f32 { return x * x; }
fn saturate(x: f32) -> f32 { return clamp(x, 0.0, 1.0); }
fn max3(v: vec3<f32>) -> f32 { return max(max(v.x, v.y), v.z); }

fn dir_uv(d: vec3<f32>) -> vec2<f32> {
    let u = atan2(d.z, d.x) / (2.0 * PI) + 0.5;
    let v = acos(clamp(d.y, -1.0, 1.0)) / PI;
    return vec2<f32>(u, v);
}

fn env_layer(d: vec3<f32>, layer: i32) -> vec3<f32> {
    return textureSampleLevel(env, env_sampler, dir_uv(d), layer, 0.0).rgb;
}

// The baked room filtered at a roughness: blends the two nearest levels.
fn env_radiance(d: vec3<f32>, roughness: f32) -> vec3<f32> {
    let f = clamp(roughness, 0.0, 1.0) * ROUGH_LEVELS;
    let i = floor(f);
    let t = f - i;
    let j = min(i + 1.0, ROUGH_LEVELS);
    return mix(env_layer(d, i32(i)), env_layer(d, i32(j)), t);
}

fn f_schlick(f0: vec3<f32>, f90: f32, dot_vh: f32) -> vec3<f32> {
    let fresnel = exp2((-5.55473 * dot_vh - 6.98316) * dot_vh);
    return f0 * (1.0 - fresnel) + vec3<f32>(f90 * fresnel);
}

fn v_ggx_smith_correlated(alpha: f32, dot_nl: f32, dot_nv: f32) -> f32 {
    let a2 = pow2(alpha);
    let gv = dot_nl * sqrt(a2 + (1.0 - a2) * pow2(dot_nv));
    let gl = dot_nv * sqrt(a2 + (1.0 - a2) * pow2(dot_nl));
    return 0.5 / max(gv + gl, EPSILON);
}

fn d_ggx(alpha: f32, dot_nh: f32) -> f32 {
    let a2 = pow2(alpha);
    let denom = pow2(dot_nh) * (a2 - 1.0) + 1.0;
    return RECIPROCAL_PI * a2 / pow2(denom);
}

fn brdf_ggx(l: vec3<f32>, v: vec3<f32>, n: vec3<f32>, f0: vec3<f32>, f90: f32, roughness: f32) -> vec3<f32> {
    let alpha = pow2(roughness);
    let h = normalize(l + v);
    let dot_nl = saturate(dot(n, l));
    let dot_nv = saturate(dot(n, v));
    let dot_nh = saturate(dot(n, h));
    let dot_vh = saturate(dot(v, h));
    let f = f_schlick(f0, f90, dot_vh);
    return f * (v_ggx_smith_correlated(alpha, dot_nl, dot_nv) * d_ggx(alpha, dot_nh));
}

fn d_charlie(roughness: f32, dot_nh: f32) -> f32 {
    let alpha = pow2(roughness);
    let inv_alpha = 1.0 / alpha;
    let cos2h = dot_nh * dot_nh;
    let sin2h = max(1.0 - cos2h, 0.0078125);
    return (2.0 + inv_alpha) * pow(sin2h, inv_alpha * 0.5) / (2.0 * PI);
}

fn v_neubelt(dot_nv: f32, dot_nl: f32) -> f32 {
    return saturate(1.0 / (4.0 * (dot_nl + dot_nv - dot_nl * dot_nv)));
}

fn brdf_sheen(l: vec3<f32>, v: vec3<f32>, n: vec3<f32>, sheen_color: vec3<f32>, sheen_roughness: f32) -> vec3<f32> {
    let h = normalize(l + v);
    let dot_nl = saturate(dot(n, l));
    let dot_nv = saturate(dot(n, v));
    let dot_nh = saturate(dot(n, h));
    return sheen_color * (d_charlie(sheen_roughness, dot_nh) * v_neubelt(dot_nv, dot_nl));
}

// Fit of the sheen's directional albedo, as in three.js.
fn ibl_sheen_brdf(n: vec3<f32>, v: vec3<f32>, roughness: f32) -> f32 {
    let dot_nv = saturate(dot(n, v));
    let r2 = roughness * roughness;
    var a: f32;
    var b: f32;
    if (roughness < 0.25) {
        a = -339.2 * r2 + 161.4 * roughness - 25.9;
        b = 44.0 * r2 - 23.7 * roughness + 3.26;
    } else {
        a = -8.48 * r2 + 14.3 * roughness - 9.95;
        b = 1.97 * r2 - 3.27 * roughness + 0.72;
    }
    var dg = exp(a * dot_nv + b);
    if (roughness >= 0.25) {
        dg = dg + 0.1 * (roughness - 0.25);
    }
    return saturate(dg * RECIPROCAL_PI);
}

// Karis's analytic fit of the split-sum environment BRDF.
fn dfg_approx(n: vec3<f32>, v: vec3<f32>, roughness: f32) -> vec2<f32> {
    let dot_nv = saturate(dot(n, v));
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = roughness * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * dot_nv)) * r.x + r.y;
    return vec2<f32>(-1.04, 1.04) * a004 + r.zw;
}

fn environment_brdf(n: vec3<f32>, v: vec3<f32>, f0: vec3<f32>, f90: f32, roughness: f32) -> vec3<f32> {
    let fab = dfg_approx(n, v, roughness);
    return f0 * fab.x + f90 * fab.y;
}

// Khronos PBR Neutral, as three.js's NeutralToneMapping.
fn neutral(color_in: vec3<f32>) -> vec3<f32> {
    let start_compression = 0.8 - 0.04;
    let desaturation = 0.15;
    var color = color_in * g.misc.y;
    let x = min(color.r, min(color.g, color.b));
    var offset = 0.04;
    if (x < 0.08) {
        offset = x - 6.25 * x * x;
    }
    color = color - offset;
    let peak = max(color.r, max(color.g, color.b));
    if (peak < start_compression) {
        return color;
    }
    let d = 1.0 - start_compression;
    let new_peak = 1.0 - d * d / (peak + d - start_compression);
    color = color * (new_peak / peak);
    let gg = 1.0 - 1.0 / (desaturation * (peak - new_peak) + 1.0);
    return mix(color, vec3<f32>(new_peak), gg);
}

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    let v = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = v * 12.92;
    let hi = 1.055 * pow(v, vec3<f32>(0.41666)) - 0.055;
    return select(hi, lo, v <= vec3<f32>(0.0031308));
}

@fragment
fn fs_main(in: VOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let o = objs[in.obj];
    // Roughness grows where the surface bends fast, so a thin highlight cannot shimmer.
    var n = normalize(in.normal);
    let dxy = max(abs(dpdx(n)), abs(dpdy(n)));
    let geometry_roughness = max(max(dxy.x, dxy.y), dxy.z);

    if (o.k.x > 0.5) {
        // The shadow under him: a soft round, darker at its middle (a texture in the web version).
        let r = length(in.color.xy - vec2<f32>(0.5)) * 2.0;
        var alpha = 0.0;
        if (r < 0.45) {
            alpha = mix(0.42, 0.2, r / 0.45);
        } else if (r < 1.0) {
            alpha = mix(0.2, 0.0, (r - 0.45) / 0.55);
        }
        return vec4<f32>(0.0, 0.0, 0.0, alpha * o.base.a);
    }

    if (!front) {
        n = -n;
    }
    let v = normalize(g.eye.xyz - in.world);

    var albedo = o.base.rgb;
    if (o.sheen.w > 0.5) {
        albedo = albedo * in.color;
    }
    let roughness = min(max(o.a.x, 0.0525) + geometry_roughness, 1.0);
    let coat = o.a.y;
    let coat_roughness = min(max(o.a.z, 0.0525) + geometry_roughness, 1.0);
    let sheen_color = o.sheen.rgb;
    let sheen_roughness = clamp(o.a.w, 0.07, 1.0);

    // A dielectric: 4% reflectance at normal incidence, all of it at grazing.
    let f0 = vec3<f32>(0.04);
    let f90 = 1.0;

    var direct_diffuse = vec3<f32>(0.0);
    var direct_specular = vec3<f32>(0.0);
    var coat_direct = vec3<f32>(0.0);
    var sheen_direct = vec3<f32>(0.0);

    for (var i = 0; i < 2; i = i + 1) {
        var l = g.key_dir.xyz;
        var c = g.key_col.rgb;
        if (i == 1) {
            l = g.rim_dir.xyz;
            c = g.rim_col.rgb;
        }
        let irradiance = saturate(dot(n, l)) * c;
        direct_diffuse = direct_diffuse + irradiance * (RECIPROCAL_PI * albedo);
        direct_specular = direct_specular + irradiance * brdf_ggx(l, v, n, f0, f90, roughness);
        coat_direct = coat_direct + irradiance * brdf_ggx(l, v, n, f0, f90, coat_roughness);
        sheen_direct = sheen_direct + irradiance * brdf_sheen(l, v, n, sheen_color, sheen_roughness);
    }

    // Hemisphere light: sky above, ground below.
    let hemi = mix(g.ground.rgb, g.sky.rgb, 0.5 * n.y + 0.5);
    let indirect_hemi = hemi * (RECIPROCAL_PI * albedo);

    // Image-based light.
    let env_i = g.misc.x;
    let rv = normalize(mix(reflect(-v, n), n, pow2(pow2(roughness))));
    let radiance = env_radiance(rv, roughness) * env_i;
    let cosine_irradiance = env_layer(n, DIFFUSE_LAYER) * env_i;
    let ibl_irradiance = cosine_irradiance * PI;

    // Multiple scattering, as three.js's computeMultiscattering.
    let fab = dfg_approx(n, v, roughness);
    let fss_ess = f0 * fab.x + f90 * fab.y;
    let ess = fab.x + fab.y;
    let ems = 1.0 - ess;
    let favg = f0 + (1.0 - f0) * 0.047619;
    let fms = fss_ess * favg / (1.0 - ems * favg);
    let single_scatter = fss_ess;
    let multi_scatter = fms * ems;
    let total_scatter = single_scatter + multi_scatter;
    let diffuse_color = albedo * (1.0 - max3(total_scatter));

    let indirect_specular = radiance * single_scatter + multi_scatter * cosine_irradiance;
    let indirect_diffuse = diffuse_color * cosine_irradiance + indirect_hemi;

    var out_light = direct_diffuse + indirect_diffuse + direct_specular + indirect_specular;

    if (max3(sheen_color) > 0.0) {
        let sheen_indirect = ibl_irradiance * sheen_color * ibl_sheen_brdf(n, v, sheen_roughness);
        let energy = 1.0 - 0.157 * max3(sheen_color);
        out_light = out_light * energy + sheen_direct + sheen_indirect;
    }

    if (coat > 0.0) {
        let rvc = normalize(mix(reflect(-v, n), n, pow2(pow2(coat_roughness))));
        let coat_radiance = env_radiance(rvc, coat_roughness) * env_i;
        let coat_indirect = coat_radiance * environment_brdf(n, v, f0, f90, coat_roughness);
        let dot_nvcc = saturate(dot(n, v));
        let fcc = f_schlick(f0, f90, dot_nvcc);
        out_light = out_light * (1.0 - coat * fcc) + (coat_direct + coat_indirect) * coat;
    }

    let mapped = neutral(out_light);
    return vec4<f32>(to_srgb(mapped), o.base.a);
}

// ---------------------------------------------------------------- blit

struct BlitOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_blit(@builtin(vertex_index) i: u32) -> BlitOut {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: BlitOut;
    out.clip = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    out.uv = vec2<f32>(p.x, 1.0 - p.y);
    return out;
}

@group(0) @binding(0) var frame: texture_2d<f32>;
@group(0) @binding(1) var frame_sampler: sampler;

// The picture is premultiplied and sRGB-encoded.
@fragment
fn fs_blit(in: BlitOut) -> @location(0) vec4<f32> {
    return textureSample(frame, frame_sampler, in.uv);
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

// For an sRGB target, which encodes on write: undo the encoding first.
@fragment
fn fs_blit_srgb(in: BlitOut) -> @location(0) vec4<f32> {
    let s = textureSample(frame, frame_sampler, in.uv);
    if (s.a <= 0.0) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(to_linear(s.rgb / s.a) * s.a, s.a);
}
