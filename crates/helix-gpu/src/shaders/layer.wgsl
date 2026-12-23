struct ViewportUniform {
    size: vec2<f32>,
    _pad: vec2<f32>,
}

struct RoundedClipEntry {
    rect: vec4<f32>,
    radii_tl_tr: vec4<f32>,
    radii_br_bl: vec4<f32>,
}

struct RoundedClipTable {
    info: vec4<u32>,
    entries: array<RoundedClipEntry, 32>,
}

struct LayerUniform {
    dst_rect: vec4<f32>,
    opacity_pad: vec4<f32>,
    clip_info: vec4<u32>,
    _pad: vec4<u32>,
}

@group(0) @binding(0) var<uniform> viewport: ViewportUniform;
@group(0) @binding(1) var<uniform> clip_table: RoundedClipTable;
@group(1) @binding(0) var layer_tex: texture_2d<f32>;
@group(1) @binding(1) var layer_sampler: sampler;
@group(1) @binding(2) var<uniform> layer_info: LayerUniform;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

fn rounded_rect_sdf(x: f32, y: f32, rect: vec4<f32>, tl_tr: vec4<f32>, br_bl: vec4<f32>) -> f32 {
    let x0 = rect.x;
    let y0 = rect.y;
    let x1 = rect.x + rect.z;
    let y1 = rect.y + rect.w;

    var has_corner = false;
    var dx = 0.0;
    var dy = 0.0;
    var rx = 0.0;
    var ry = 0.0;

    if (x < x0 + tl_tr.x && y < y0 + tl_tr.y) {
        has_corner = true;
        dx = x0 + tl_tr.x - x;
        dy = y0 + tl_tr.y - y;
        rx = tl_tr.x;
        ry = tl_tr.y;
    } else if (x > x1 - tl_tr.z && y < y0 + tl_tr.w) {
        has_corner = true;
        dx = x - (x1 - tl_tr.z);
        dy = y0 + tl_tr.w - y;
        rx = tl_tr.z;
        ry = tl_tr.w;
    } else if (x > x1 - br_bl.x && y > y1 - br_bl.y) {
        has_corner = true;
        dx = x - (x1 - br_bl.x);
        dy = y - (y1 - br_bl.y);
        rx = br_bl.x;
        ry = br_bl.y;
    } else if (x < x0 + br_bl.z && y > y1 - br_bl.w) {
        has_corner = true;
        dx = x0 + br_bl.z - x;
        dy = y - (y1 - br_bl.w);
        rx = br_bl.z;
        ry = br_bl.w;
    }

    if (has_corner && rx > 0.0 && ry > 0.0) {
        let nx = dx / rx;
        let ny = dy / ry;
        let norm = sqrt(nx * nx + ny * ny);
        if (norm < 1e-6) {
            return -min(rx, ry);
        }
        let gx = nx / rx;
        let gy = ny / ry;
        let grad_len = sqrt(gx * gx + gy * gy);
        return (norm - 1.0) / grad_len;
    }

    let d_left = x0 - x;
    let d_right = x - x1;
    let d_top = y0 - y;
    let d_bottom = y - y1;
    return max(max(d_left, d_right), max(d_top, d_bottom));
}

fn eval_clip_coverage(pos: vec2<f32>, clip_start: u32, clip_count: u32) -> f32 {
    var cov = 1.0;
    let max_count = clip_table.info.x;
    for (var i = 0u; i < clip_count; i = i + 1u) {
        let idx = clip_start + i;
        if (idx >= 32u || idx >= max_count) {
            break;
        }
        let entry = clip_table.entries[idx];
        let sdf = rounded_rect_sdf(pos.x, pos.y, entry.rect, entry.radii_tl_tr, entry.radii_br_bl);
        cov = cov * clamp(0.5 - sdf, 0.0, 1.0);
        if (cov <= 0.0) {
            return 0.0;
        }
    }
    return cov;
}

@vertex
fn vs_main(@location(0) unit_pos: vec2<f32>) -> VertexOut {
    let px = layer_info.dst_rect.x + unit_pos.x * layer_info.dst_rect.z;
    let py = layer_info.dst_rect.y + unit_pos.y * layer_info.dst_rect.w;
    let ndc_x = (px / viewport.size.x) * 2.0 - 1.0;
    let ndc_y = 1.0 - (py / viewport.size.y) * 2.0;

    var out: VertexOut;
    out.position = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.uv = unit_pos;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let texel = textureSample(layer_tex, layer_sampler, in.uv);
    var scale = layer_info.opacity_pad.x;
    if (layer_info.clip_info.y > 0u) {
        scale = scale * eval_clip_coverage(in.position.xy, layer_info.clip_info.x, layer_info.clip_info.y);
    }
    let out_p = texel * scale;
    if (out_p.a <= 0.0) {
        discard;
    }
    return out_p;
}
