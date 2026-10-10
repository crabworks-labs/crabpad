// M2.1 管线 v2 着色器：quad 实例化（背景纯色入口 + 图集字形入口共享顶点阶段）。
// 实例格式固定 48B：rect(x,y,w,h, 物理像素左上原点) + color(直 alpha RGBA) + uv(u0,v0,u1,v1)。
// 未用槽位写 rect=(0,0,0,0) → 六顶点退化同点 → 不产生片元（行级槽位补零策略）。
// 采样：图集按整数字形矩形 1:1 对齐 + 最近邻 → texel 中心与实例像素中心重合，
// 与 M1 的 CPU 逐像素混合逐像素一致（无 bleed 也无需 padding）。

struct Uniforms {
    // viewport = 帧物理像素尺寸；offset = 整层平移（滚动用，免重建实例）
    viewport: vec2<f32>,
    offset: vec2<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var atlas_tex: texture_2d<f32>;
@group(0) @binding(2) var atlas_smp: sampler;

struct VsIn {
    @builtin(vertex_index) vi: u32,
    @location(0) rect: vec4<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv: vec4<f32>,
};

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) local: vec2<f32>,
    @location(3) size: vec2<f32>,
    @location(4) shape: vec4<f32>,
};

@vertex
fn vs(in: VsIn) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let c = corners[in.vi];
    let p = in.rect.xy + in.rect.zw * c + u.offset;

    var out: VsOut;
    // 像素 → NDC：y 轴翻转（帧坐标 top-down，NDC y 向上）
    out.pos = vec4<f32>(
        p.x / u.viewport.x * 2.0 - 1.0,
        1.0 - p.y / u.viewport.y * 2.0,
        0.0,
        1.0,
    );
    out.color = in.color;
    out.uv = mix(in.uv.xy, in.uv.zw, c);
    out.local = c * in.rect.zw;
    out.size = in.rect.zw;
    out.shape = in.uv;
    return out;
}

// 字形：图集直 alpha 采样 × 实例色 → 预乘输出（blend = One / OneMinusSrcAlpha，
// 与 M1 的 src-over 直 alpha 数学一致）。背景层图集区未采样（fs_bg）。
@fragment
fn fs_text(in: VsOut) -> @location(0) vec4<f32> {
    let s = textureSample(atlas_tex, atlas_smp, in.uv);
    let a = s.a * in.color.a;
    return vec4<f32>(s.rgb * in.color.rgb * a, a);
}

// Native backgrounds share premultiplied src-over with glyphs.
@fragment
fn fs_bg(in: VsOut) -> @location(0) vec4<f32> {
    var coverage = 1.0;
    if in.shape.x == -1.0 {
        let radius = in.shape.y;
        let q = abs(in.local - in.size * 0.5) - (in.size * 0.5 - vec2<f32>(radius));
        let distance = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
        coverage = clamp(0.5 - distance, 0.0, 1.0);
    } else if in.shape.x == -2.0 {
        let delta = in.shape.yz;
        let half_width = in.shape.w;
        let start = vec2<f32>(half_width) + max(-delta, vec2<f32>(0.0));
        let ab = delta;
        let t = clamp(dot(in.local - start, ab) / max(dot(ab, ab), 0.00001), 0.0, 1.0);
        let distance = length(in.local - start - t * ab);
        coverage = clamp(half_width + 0.5 - distance, 0.0, 1.0);
    }
    let a = in.color.a * coverage;
    return vec4<f32>(in.color.rgb * a, a);
}
