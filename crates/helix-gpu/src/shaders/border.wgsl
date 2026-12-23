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

struct BorderInstance {
    border_rect: vec4<f32>,
    padding_rect: vec4<f32>,
    outer_tl_tr: vec4<f32>,
    outer_br_bl: vec4<f32>,
    inner_tl_tr: vec4<f32>,
    inner_br_bl: vec4<f32>,
    color_top: vec4<f32>,
    color_right: vec4<f32>,
    color_bottom: vec4<f32>,
    color_left: vec4<f32>,
    styles: vec4<u32>,
    clip_info: vec4<u32>,
}

@group(0) @binding(0) var<uniform> viewport: ViewportUniform;
@group(0) @binding(1) var<uniform> clip_table: RoundedClipTable;
@group(0) @binding(2) var<storage, read> borders: array<BorderInstance>;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) instance_idx: u32,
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

fn box_cov(x: f32, y: f32, rect: vec4<f32>, tl_tr: vec4<f32>, br_bl: vec4<f32>) -> f32 {
    if (rect.z <= 0.0 || rect.w <= 0.0) {
        return 0.0;
    }
    let has_r = (tl_tr.x + tl_tr.y + tl_tr.z + tl_tr.w + br_bl.x + br_bl.y + br_bl.z + br_bl.w) > 0.0;
    if (!has_r) {
        if (x >= rect.x && x <= rect.x + rect.z && y >= rect.y && y <= rect.y + rect.w) {
            return 1.0;
        }
        return 0.0;
    }
    let sdf = rounded_rect_sdf(x, y, rect, tl_tr, br_bl);
    return clamp(0.5 - sdf, 0.0, 1.0);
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

fn pos_mod(x: f32, m: f32) -> f32 {
    return x - floor(x / m) * m;
}

fn shade_color(c: vec4<f32>, darken: bool) -> vec4<f32> {
    let f = select(1.35, 0.65, darken);
    return vec4<f32>(clamp(c.rgb * f, vec3<f32>(0.0), vec3<f32>(1.0)), c.a);
}

@vertex
fn vs_main(
    @location(0) unit_pos: vec2<f32>,
    @builtin(instance_index) instance_idx: u32,
) -> VertexOut {
    let b = borders[instance_idx];
    let pad = 1.0;
    let px = (b.border_rect.x - pad) + unit_pos.x * (b.border_rect.z + pad * 2.0);
    let py = (b.border_rect.y - pad) + unit_pos.y * (b.border_rect.w + pad * 2.0);
    let ndc_x = (px / viewport.size.x) * 2.0 - 1.0;
    let ndc_y = 1.0 - (py / viewport.size.y) * 2.0;

    var out: VertexOut;
    out.position = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.instance_idx = instance_idx;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let b = borders[in.instance_idx];
    let pos = in.position.xy;
    let outer_cov = box_cov(pos.x, pos.y, b.border_rect, b.outer_tl_tr, b.outer_br_bl);
    if (outer_cov <= 0.0) {
        discard;
    }
    let inner_cov = box_cov(pos.x, pos.y, b.padding_rect, b.inner_tl_tr, b.inner_br_bl);
    var ring_cov = clamp(outer_cov - inner_cov, 0.0, 1.0);
    if (ring_cov <= 0.0) {
        discard;
    }
    if (b.clip_info.y > 0u) {
        ring_cov = ring_cov * eval_clip_coverage(pos, b.clip_info.x, b.clip_info.y);
        if (ring_cov <= 0.0) {
            discard;
        }
    }

    let bx0 = b.border_rect.x;
    let by0 = b.border_rect.y;
    let bx1 = bx0 + b.border_rect.z;
    let by1 = by0 + b.border_rect.w;
    let px0 = b.padding_rect.x;
    let py0 = b.padding_rect.y;
    let px1 = px0 + b.padding_rect.z;
    let py1 = py0 + b.padding_rect.w;

    let w_top = max(py0 - by0, 0.0);
    let w_bot = max(by1 - py1, 0.0);
    let w_left = max(px0 - bx0, 0.0);
    let w_right = max(bx1 - px1, 0.0);

    let inf = 1e30;
    let d_top = select(inf, (pos.y - by0) / w_top, w_top > 0.0);
    let d_right = select(inf, (bx1 - pos.x) / w_right, w_right > 0.0);
    let d_bot = select(inf, (by1 - pos.y) / w_bot, w_bot > 0.0);
    let d_left = select(inf, (pos.x - bx0) / w_left, w_left > 0.0);

    // Side: 0=Top, 1=Right, 2=Bottom, 3=Left
    var side = 0u;
    var best_d = d_top;
    if (d_right < best_d) {
        side = 1u;
        best_d = d_right;
    }
    if (d_bot < best_d) {
        side = 2u;
        best_d = d_bot;
    }
    if (d_left < best_d) {
        side = 3u;
    }

    var color = b.color_top;
    var style = b.styles.x;
    var dist_along = pos.x - bx0;
    var dist_outer = pos.y - by0;
    var width = w_top;
    if (side == 1u) {
        color = b.color_right;
        style = b.styles.y;
        dist_along = pos.y - by0;
        dist_outer = bx1 - pos.x;
        width = w_right;
    } else if (side == 2u) {
        color = b.color_bottom;
        style = b.styles.z;
        dist_along = pos.x - bx0;
        dist_outer = by1 - pos.y;
        width = w_bot;
    } else if (side == 3u) {
        color = b.color_left;
        style = b.styles.w;
        dist_along = pos.y - by0;
        dist_outer = pos.x - bx0;
        width = w_left;
    }

    if (style == 0u || color.a <= 0.0 || width <= 0.0) {
        discard;
    }
    if (style == 2u) {
        let dash = max(width * 3.0, 2.0);
        let gap = max(width * 2.0, 2.0);
        if (pos_mod(dist_along, dash + gap) >= dash) {
            discard;
        }
    } else if (style == 3u) {
        let dot = max(width, 1.0);
        if (pos_mod(dist_along, dot * 2.0) >= dot) {
            discard;
        }
    } else if (style == 4u && width >= 3.0) {
        let third = width / 3.0;
        if (dist_outer > third && dist_outer < width - third) {
            discard;
        }
    } else if (style == 5u || style == 6u) {
        let outer_dark = (style == 5u);
        let is_outer = (dist_outer < width * 0.5);
        let is_tl = (side == 0u || side == 3u);
        let darken = select(outer_dark != is_tl, outer_dark == is_tl, is_outer);
        color = shade_color(color, darken);
    } else if (style == 7u || style == 8u) {
        let is_tl = (side == 0u || side == 3u);
        let darken = select(!is_tl, is_tl, style == 7u);
        color = shade_color(color, darken);
    }

    let a = color.a * ring_cov;
    if (a <= 0.0) {
        discard;
    }
    return vec4<f32>(color.rgb * a, a);
}
