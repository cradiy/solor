fn sd_elliptical_box_dist(p_iso: vec2f, b_iso: vec2f, r: f32, inv_stretch: f32) -> f32 {
    let sx = select(1.0, -1.0, p_iso.x < 0.0);
    let sy = select(1.0, -1.0, p_iso.y < 0.0);
    let q = abs(p_iso) - b_iso + r;
    var d_iso: f32;
    var g_iso: vec2f;
    if q.x > 0.0 && q.y >= 0.0 {
        let len = length(q);
        d_iso = len - r;
        g_iso = select(
            vec2f(sx * 0.70710678, sy * 0.70710678),
            vec2f(sx * q.x, sy * q.y) / len,
            len > 1e-6,
        );
    } else if q.x > q.y {
        d_iso = q.x - r;
        g_iso = vec2f(sx, 0.0);
    } else {
        d_iso = q.y - r;
        g_iso = vec2f(0.0, sy);
    }
    let g_phys = vec2f(g_iso.x * inv_stretch, g_iso.y);
    return d_iso / max(length(g_phys), 1e-4);
}

fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let orig = sample_first(uv);
    if orig.a <= 0.0 {
        return orig;
    }
    let hw = params.z;
    let s_idx = floor(max(params.w, 0.0) / 1024.0);
    let hh = max(params.w - s_idx * 1024.0, 0.0);
    if hw <= 0.5 || hh <= 0.5 {
        return orig;
    }
    let cap_stretch = clamp(1.0 + s_idx * 0.01, 1.0, 2.0);
    let inv_stretch = 1.0 / cap_stretch;
    let pos = uv * size - vec2f(params.x, params.y);
    let half_iso = vec2f(hw * inv_stretch, hh);
    let max_r = min(half_iso.x, half_iso.y);
    let dist = sd_elliptical_box_dist(vec2f(pos.x * inv_stretch, pos.y), half_iso, max_r, inv_stretch);
    let px_size = max(layer_texel_size().x * size.x, 0.001);
    let keep = clamp(0.5 + (dist + 0.30) / px_size, 0.0, 1.0);
    return orig * keep;
}
