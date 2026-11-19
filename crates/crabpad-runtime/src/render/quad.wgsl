// M2.1 管线 v2 着色器：quad 实例化（背景纯色入口 + 图集字形入口 + 图集图像入口，
// 三者共享顶点阶段与实例格式）。
// 实例格式固定 48B：rect(x,y,w,h, 物理像素左上原点) + color(直 alpha RGBA) + uv(u0,v0,u1,v1)。
// 未用槽位写 rect=(0,0,0,0) → 六顶点退化同点 → 不产生片元（行级槽位补零策略）。
// 采样：图集按整数字形矩形 1:1 对齐 + 最近邻 → texel 中心与实例像素中心重合，
// 与 M1 的 CPU 逐像素混合逐像素一致（无 bleed 也无需 padding）。

struct Uniforms {
    // viewport = 帧物理像素尺寸；offset = 整层平移（滚动用，免重建实例）
    viewport: vec2<f32>,
    offset: vec2<f32>,
    origin: vec2<f32>,
    padding: vec2<f32>,
};

struct TransformUniforms {
    row_x: vec4<f32>,
    row_y: vec4<f32>,
    info: vec4<f32>,
    planes: array<vec4<f32>, 132>,
};
@group(1) @binding(0) var<uniform> transform_u: TransformUniforms;

fn transform_point(point: vec2<f32>) -> vec2<f32> {
    let p=vec3<f32>(point,1.0);
    return vec2<f32>(dot(transform_u.row_x.xyz,p),dot(transform_u.row_y.xyz,p));
}

fn outside_clip(point: vec2<f32>) -> bool {
    for (var i=0u; i<u32(transform_u.info.x); i=i+1u) {
        let plane=transform_u.planes[i];
        let distance=dot(plane.xyz,vec3<f32>(point,1.0));
        if distance<0.0 || (plane.w>0.0 && distance==0.0) { return true; }
    }
    return false;
}

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var atlas_tex: texture_2d<f32>;
@group(0) @binding(2) var atlas_smp: sampler;
// 图像层（fs_img）专用：解码位图装箱进第二张图集，linear 过滤（图会被缩放，
// 字形不会）。三层共用一套 bind group layout，未被某入口使用的条目留空即可。
@group(0) @binding(3) var img_atlas: texture_2d<f32>;
@group(0) @binding(4) var img_smp: sampler;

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
    @location(5) world: vec2<f32>,
};

@vertex
fn vs(in: VsIn) -> VsOut {
    return quad_vertex(in,false);
}

@vertex
fn vs_text(in: VsIn) -> VsOut {
    return quad_vertex(in,true);
}

fn quad_vertex(in: VsIn, text: bool) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let c = corners[in.vi];
    let pad=select(0.0,0.5,text && transform_u.info.y>0.0 && all(in.rect.zw>vec2<f32>(0.0)));
    let local=c*(in.rect.zw+vec2<f32>(pad*2.0))-vec2<f32>(pad);
    let world=transform_point(in.rect.xy + local + u.offset);
    let p = world-u.origin;

    var out: VsOut;
    // 像素 → NDC：y 轴翻转（帧坐标 top-down，NDC y 向上）
    out.pos = vec4<f32>(
        p.x / u.viewport.x * 2.0 - 1.0,
        1.0 - p.y / u.viewport.y * 2.0,
        0.0,
        1.0,
    );
    out.color = in.color;
    out.uv = mix(in.uv.xy, in.uv.zw, local/max(in.rect.zw,vec2<f32>(0.00001)));
    out.local = local;
    out.size = in.rect.zw;
    out.shape = in.uv;
    out.world = world;
    return out;
}

// 字形：图集直 alpha 采样 × 实例色 → 预乘输出（blend = One / OneMinusSrcAlpha，
// 与 M1 的 src-over 直 alpha 数学一致）。背景层图集区未采样（fs_bg）。
fn glyph_texel(point: vec2<i32>, bounds: vec4<i32>) -> vec4<f32> {
    if any(point<bounds.xy) || any(point>=bounds.zw) { return vec4<f32>(0.0); }
    let color=textureLoad(atlas_tex,point,0);
    return vec4<f32>(color.rgb*color.a,color.a);
}

@fragment
fn fs_text(in: VsOut) -> @location(0) vec4<f32> {
    if outside_clip(in.world) { discard; }
    if transform_u.info.y>0.0 {
        let dimensions=vec2<f32>(textureDimensions(atlas_tex));
        let bounds=vec4<i32>(round(in.shape*vec4<f32>(dimensions,dimensions)));
        let texel=in.uv*dimensions-vec2<f32>(0.5);
        let start=vec2<i32>(floor(texel));
        let fraction=fract(texel);
        let top=mix(glyph_texel(start,bounds),glyph_texel(start+vec2<i32>(1,0),bounds),fraction.x);
        let bottom=mix(glyph_texel(start+vec2<i32>(0,1),bounds),glyph_texel(start+vec2<i32>(1,1),bounds),fraction.x);
        let color=mix(top,bottom,fraction.y);
        return vec4<f32>(color.rgb*in.color.rgb*in.color.a,color.a*in.color.a);
    }
    let s = textureSample(atlas_tex, atlas_smp, in.uv);
    let a = s.a * in.color.a;
    return vec4<f32>(s.rgb * in.color.rgb * a, a);
}

// 图像：解码位图（直 alpha RGBA）装箱进图像图集，按实例 uv 采样子矩形。
// in.color.rgb 恒 1（不 tint），in.color.a = 元素 opacity 链 → 与文本同一
// 预乘 src-over 数学。uv 已在 CPU 侧内缩半纹素，linear 过滤插不到相邻条目。
@fragment
fn fs_img(in: VsOut) -> @location(0) vec4<f32> {
    if outside_clip(in.world) { discard; }
    let s = textureSample(img_atlas, img_smp, in.uv);
    let a = s.a * in.color.a;
    return vec4<f32>(s.rgb * a, a);
}

struct ShadowIn {
    @builtin(vertex_index) vi: u32,
    @location(0) rect: vec4<f32>,
    @location(1) color: vec4<f32>,
    @location(2) caster: vec4<f32>,
    @location(3) clip: vec4<f32>,
    @location(4) params: vec4<f32>,
};

struct ShadowOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) point: vec2<f32>,
    @location(1) @interpolate(flat) color: vec4<f32>,
    @location(2) @interpolate(flat) caster: vec4<f32>,
    @location(3) @interpolate(flat) clip: vec4<f32>,
    @location(4) @interpolate(flat) params: vec4<f32>,
    @location(5) world: vec2<f32>,
};

@vertex
fn vs_shadow(in: ShadowIn) -> ShadowOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let point = in.rect.xy + in.rect.zw * corners[in.vi];
    let world=transform_point(point+u.offset);
    let p=world-u.origin;
    var out: ShadowOut;
    out.pos = vec4<f32>(p.x / u.viewport.x * 2.0 - 1.0, 1.0 - p.y / u.viewport.y * 2.0, 0.0, 1.0);
    out.point = point;
    out.color = in.color;
    out.caster = in.caster;
    out.clip = in.clip;
    out.params = in.params;
    out.world = world;
    return out;
}

fn shadow_distance(point: vec2<f32>, rect: vec4<f32>, radius: f32) -> f32 {
    let half = rect.zw * 0.5;
    let q = abs(point - rect.xy - half) - (half - vec2<f32>(radius));
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

// Bounded quadratic falloff, not a Gaussian blur. The owner edge is a separate
// hard mask: blur never fills a transparent outer owner or spills an inset.
@fragment
fn fs_shadow(in: ShadowOut) -> @location(0) vec4<f32> {
    if outside_clip(in.world) { discard; }
    let clip_distance = shadow_distance(in.point, in.clip, in.params.y);
    let inset = in.params.w > 0.5;
    let mask = select(clamp(clip_distance + 0.5, 0.0, 1.0), clamp(0.5 - clip_distance, 0.0, 1.0), inset);
    var coverage = 1.0;
    if in.caster.z > 0.0 && in.caster.w > 0.0 {
        let distance = shadow_distance(in.point, in.caster, in.params.x);
        let signed_distance = select(distance, -distance, inset);
        if in.params.z > 0.0 {
            let t = clamp(signed_distance / in.params.z, 0.0, 1.0);
            coverage = (1.0 - t) * (1.0 - t);
        } else {
            coverage = clamp(0.5 - signed_distance, 0.0, 1.0);
        }
    } else if !inset {
        coverage = 0.0;
    }
    let a = in.color.a * coverage * mask;
    return vec4<f32>(in.color.rgb * a, a);
}

// Offscreen layers contain premultiplied pixels. Apply group opacity once to
// all four channels; fs_img would incorrectly multiply their alpha again.
struct LayerUniforms {
    rect: vec4<f32>,
    viewport_alpha: vec4<f32>,
    origin: vec4<f32>,
    mask_rect: vec4<f32>,
    mask_x: vec4<f32>,
    mask_y: vec4<f32>,
    mask_info: vec4<f32>,
    mask_radii_top: vec4<f32>,
    mask_radii_bottom: vec4<f32>,
    owner_rect: vec4<f32>,
    owner_radii_top: vec4<f32>,
    owner_radii_bottom: vec4<f32>,
};
@group(2) @binding(0) var<uniform> layer_u: LayerUniforms;
@group(2) @binding(1) var layer_tex: texture_2d<f32>;
@group(2) @binding(2) var layer_smp: sampler;

struct LayerOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) world: vec2<f32>,
};

@vertex
fn vs_layer(@builtin(vertex_index) vi: u32) -> LayerOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let c = corners[vi];
    let p = layer_u.rect.xy + layer_u.rect.zw * c;
    var out: LayerOut;
    out.pos = vec4<f32>(p.x / layer_u.viewport_alpha.x * 2.0 - 1.0,
        1.0 - p.y / layer_u.viewport_alpha.y * 2.0, 0.0, 1.0);
    out.uv = c * layer_u.rect.zw / vec2<f32>(textureDimensions(layer_tex));
    out.world=p+layer_u.origin.xy;
    return out;
}

fn corner_distance(point: vec2<f32>, rect: vec4<f32>, top: vec4<f32>, bottom: vec4<f32>) -> f32 {
    let local=point-rect.xy;
    var distance=max(max(-local.x,-local.y),max(local.x-rect.z,local.y-rect.w));
    var corners=array<vec2<f32>,4>(top.xy,top.zw,bottom.xy,bottom.zw);
    for (var i=0u; i<4u; i=i+1u) {
        let r=corners[i];
        let dx=select(rect.z-local.x,local.x,i==0u || i==3u);
        let dy=select(rect.w-local.y,local.y,i<2u);
        if r.x>0.0 && r.y>0.0 && dx<r.x && dy<r.y {
            let normalized=(vec2<f32>(dx,dy)-r)/r;
            distance=max(distance,(length(normalized)-1.0)*min(r.x,r.y));
        }
    }
    return distance;
}

fn curve_coverage(distance: f32) -> f32 {
    let gradient=max(length(vec2<f32>(dpdx(distance),dpdy(distance))),0.00001);
    return clamp(0.5-distance/gradient,0.0,1.0);
}

@fragment
fn fs_layer(in: LayerOut) -> @location(0) vec4<f32> {
    var coverage=1.0;
    if layer_u.mask_info.y>0.0 {
        let point=vec3<f32>(in.world,1.0);
        let local=vec2<f32>(dot(layer_u.mask_x.xyz,point),dot(layer_u.mask_y.xyz,point));
        let distance=corner_distance(local,layer_u.mask_rect,layer_u.mask_radii_top,layer_u.mask_radii_bottom);
        if layer_u.mask_info.z==0.0 {
            coverage=curve_coverage(distance);
        } else {
            let owner=corner_distance(local,layer_u.owner_rect,layer_u.owner_radii_top,layer_u.owner_radii_bottom);
            let inset=layer_u.mask_info.z>1.5;
            let mask=select(1.0-curve_coverage(owner),curve_coverage(owner),inset);
            let signed_distance=select(distance,-distance,inset);
            var ink=curve_coverage(signed_distance);
            if layer_u.mask_info.w>0.0 {
                let t=clamp(signed_distance/layer_u.mask_info.w,0.0,1.0);
                ink=(1.0-t)*(1.0-t);
            }
            if layer_u.mask_rect.z<=0.0 || layer_u.mask_rect.w<=0.0 { ink=select(0.0,1.0,inset); }
            coverage=mask*ink;
            if layer_u.mask_info.z>=3.0 {
                let p=local-layer_u.owner_rect.xy;
                let size=layer_u.owner_rect.zw;
                let widths=vec4<f32>(layer_u.mask_rect.y-layer_u.owner_rect.y,
                    layer_u.owner_rect.x+size.x-layer_u.mask_rect.x-layer_u.mask_rect.z,
                    layer_u.owner_rect.y+size.y-layer_u.mask_rect.y-layer_u.mask_rect.w,
                    layer_u.mask_rect.x-layer_u.owner_rect.x);
                let fractions=vec4<f32>(p.y,size.x-p.x,size.y-p.y,p.x)/max(widths,vec4<f32>(0.00001));
                var selected=0u;
                var best=1e30;
                for (var i=0u; i<4u; i=i+1u) {
                    if widths[i]>0.0 && fractions[i]<best { best=fractions[i]; selected=i; }
                }
                if selected!=u32(layer_u.mask_info.z-3.0) { coverage=0.0; }
            }
        }
    }
    return textureSample(layer_tex, layer_smp, in.uv) * (layer_u.viewport_alpha.z*coverage);
}

// Native backgrounds share premultiplied src-over with glyphs.
@fragment
fn fs_bg(in: VsOut) -> @location(0) vec4<f32> {
    if outside_clip(in.world) { discard; }
    var coverage = 1.0;
    if in.shape.x == -1.0 {
        let radius = in.shape.y;
        let q = abs(in.local - in.size * 0.5) - (in.size * 0.5 - vec2<f32>(radius));
        let distance = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
        coverage = clamp(0.5 - distance, 0.0, 1.0);
    } else if in.shape.x == -3.0 {
        // 投影：真矩形 = quad 内缩 pad，按圆角矩形 SDF 的**外距离**连续衰减。
        // (1-t)^2 在 t=1 处导数为 0 ⇒ 外边界没有可见接缝；t=0 处（真矩形边缘）
        // 取满 alpha，被卡片本身盖住的那一半正好补上 CSS 高斯把墨色摊进内侧的损失。
        let radius = in.shape.y;
        let blur = in.shape.z;
        let pad = in.shape.w;
        let inner = in.size - vec2<f32>(pad * 2.0);
        let q = abs(in.local - vec2<f32>(pad) - inner * 0.5) - (inner * 0.5 - vec2<f32>(radius));
        let distance = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
        let t = clamp(distance / blur, 0.0, 1.0);
        coverage = (1.0 - t) * (1.0 - t);
    } else if in.shape.x == -4.0 {
        // 边框环：rect 即元素外框，SDF 只保留外沿 stroke 宽的带。
        // 背景为 transparent 时环内不着色（旧实现的整块填充会漏底色，见 §15）。
        let radius = in.shape.y;
        let stroke = in.shape.z;
        let half = in.size * 0.5;
        let q = abs(in.local - half) - (half - vec2<f32>(radius));
        let distance = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
        coverage = clamp(min(-distance, distance + stroke) + 0.5, 0.0, 1.0);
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
