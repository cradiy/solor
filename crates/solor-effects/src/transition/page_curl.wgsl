const PI: f32 = 3.14159265;

fn curl_sample_linear(is_second: bool, uv: vec2f) -> vec4f {
    if is_second {
        return sample_second_linear(uv);
    }
    return sample_first_linear(uv);
}

fn curl_rect_coverage(q: vec2f, min_x: f32, max_x: f32, h: f32) -> f32 {
    let dx = min(q.x - min_x, max_x - q.x);
    let dy = min(q.y, h - q.y);
    return smoothstep(-0.6, 0.6, min(dx, dy));
}

fn curl_rect_outside_dist(q: vec2f, min_x: f32, max_x: f32, h: f32) -> f32 {
    let ox = max(min_x - q.x, max(q.x - max_x, 0.0));
    let oy = max(-q.y, max(q.y - h, 0.0));
    return length(vec2f(ox, oy));
}

fn curl_shade_color(c: vec4f, shade: f32, spec: f32) -> vec4f {
    let lit = min(c.rgb * shade + vec3f(spec * c.a), vec3f(c.a));
    return vec4f(lit, c.a);
}

fn curl_over(top: vec4f, cov: f32, bottom: vec4f) -> vec4f {
    let t = top * clamp(cov, 0.0, 1.0);
    return t + bottom * (1.0 - t.a);
}

fn curl_back_sample(
    q: vec2f,
    size: vec2f,
    mode: u32,
    back_bleed: f32,
    back_tint: vec3f,
) -> vec4f {
    let inv_size = vec2f(1.0) / size;
    if mode >= 2u {
        // Two-page spread: the back of the curling leaf is the opposite page of `second`.
        let back_uv = clamp(vec2f((size.x - q.x) * inv_size.x, q.y * inv_size.y), vec2f(0.0), vec2f(1.0));
        return sample_second_linear(back_uv);
    }
    let uv = clamp(q * inv_size, vec2f(0.0), vec2f(1.0));
    let src = curl_sample_linear(mode == 1u, uv);
    let tint_premul = back_tint * src.a;
    return vec4f(mix(tint_premul, src.rgb, back_bleed), src.a);
}

fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let w = max(size.x, 1.0);
    let h = max(size.y, 1.0);
    let safe_size = vec2f(w, h);
    let inv_size = vec2f(1.0) / safe_size;

    let packed = u32(max(params.w, 0.0) + 0.5);
    let mode = packed & 3u;
    let shadow_strength = f32((packed >> 2u) & 15u) / 15.0;
    let back_bleed = f32((packed >> 6u) & 15u) / 15.0;
    let back_tint = vec3f(
        f32((packed >> 10u) & 15u) / 15.0,
        f32((packed >> 14u) & 15u) / 15.0,
        f32((packed >> 18u) & 15u) / 15.0,
    );

    let angle = params.x;
    let n = vec2f(cos(angle), sin(angle));
    let fold_c = params.y * w;
    let r = max(params.z * w, 0.0);

    let is_spread = mode >= 2u;
    let half_w = w * 0.5;
    let leaf_min_x = select(0.0, half_w, mode == 2u);
    let leaf_max_x = select(w, half_w, mode == 3u);
    // Extend coverage slightly across the bound spine edge in spread mode so the landed leaf
    // meets the center spine without a subpixel seam.
    let flap_min_x = select(leaf_min_x, leaf_min_x - 0.75, mode == 2u);
    let flap_max_x = select(leaf_max_x, leaf_max_x + 0.75, mode == 3u);

    let p = uv * safe_size;
    let d = dot(p, n) - fold_c;

    // Determine which layer sits underneath at this pixel when the curling leaf moves away.
    var under_is_second: bool;
    if mode == 0u {
        under_is_second = true;
    } else if mode == 1u {
        under_is_second = false;
    } else if mode == 2u {
        under_is_second = p.x >= half_w;
    } else {
        under_is_second = p.x < half_w;
    }
    let under_base = curl_sample_linear(under_is_second, uv);

    // Subtle lift-only spine gutter shadow in two-page spread mode (zero at rest).
    let lift_factor = clamp(r / max(w * 0.025, 4.0), 0.0, 1.0);
    var spine_shade = 1.0;
    if is_spread && lift_factor > 0.0 {
        let spine_dist = abs(p.x - half_w);
        let gutter_w = max(w * 0.03, 10.0);
        let g = clamp(1.0 - spine_dist / gutter_w, 0.0, 1.0);
        spine_shade = 1.0 - 0.14 * shadow_strength * lift_factor * g * g;
    }

    let flap_shadow_span = max(r * 0.95, 8.0);
    let ridge_p = p - n * d;
    let out_y = max(-ridge_p.y, max(ridge_p.y - h, 0.0));
    let y_fade = clamp(1.0 - out_y / max(r * 1.2, 12.0), 0.0, 1.0);

    // Region 1: past the outer edge of the cylinder -> pure underlying page with cast shadow.
    if d >= r {
        let shadow_span = max(r * 1.45, 10.0);
        let past = d - r;
        let s = clamp(1.0 - past / shadow_span, 0.0, 1.0);
        let under_shade = (1.0 - 0.42 * shadow_strength * lift_factor * s * s * y_fade) * spine_shade;
        return curl_shade_color(under_base, under_shade, 0.0);
    }

    // Region 2: on the cylinder arc (0 <= d < r).
    if d >= 0.0 && r > 0.05 {
        let u = clamp(d / r, 0.0, 1.0);
        let theta = asin(u);
        let cos_t = sqrt(max(1.0 - u * u, 0.0));

        // Underlying page visible behind the cylinder (continuous with Region 1 at d == r).
        let contact = mix(0.46, 0.42, u) * y_fade;
        let under_shade = (1.0 - contact * shadow_strength * lift_factor) * spine_shade;
        var out = curl_shade_color(under_base, under_shade, 0.0);

        // Cylinder outer edge AA applied ONCE after compositing back over front so front pixels
        // never bleed through an opaque back face along the `d == r` silhouette.
        let edge_aa = smoothstep(0.0, 1.0, r - d);

        let q_front = p + n * (r * theta - d);
        let q_back = p + n * (r * (PI - theta) - d);
        let front_raw_cov = curl_rect_coverage(q_front, leaf_min_x, leaf_max_x, h);
        let back_raw_cov = curl_rect_coverage(q_back, flap_min_x, flap_max_x, h);

        var cyl_col = vec4f(0.0);
        var cyl_cov = 0.0;
        if front_raw_cov > 0.001 {
            let front_uv = clamp(q_front * inv_size, vec2f(0.0), vec2f(1.0));
            let front_col = curl_sample_linear(mode == 1u, front_uv);
            // Carry the lifted flap's drop shadow continuously across `d == 0` onto the curving front.
            let back_out = curl_rect_outside_dist(q_back, leaf_min_x, leaf_max_x, h);
            let bs = clamp(1.0 - back_out / flap_shadow_span, 0.0, 1.0);
            let front_flap_shade = 1.0 - 0.34 * shadow_strength * lift_factor * bs * bs;
            let front_shade = (0.82 + 0.18 * cos_t) * front_flap_shade * spine_shade;
            cyl_col = curl_shade_color(front_col, front_shade, 0.0) * front_raw_cov;
            cyl_cov = front_raw_cov;
        }

        if back_raw_cov > 0.001 {
            let back_col = curl_back_sample(q_back, safe_size, mode, back_bleed, back_tint);
            let ridge_shade = 0.78 + 0.22 * sin(u * PI);
            let ridge_spec = 0.09 * lift_factor * pow(max(1.0 - abs(u - 0.56) * 2.2, 0.0), 2.0);
            let lit_back = curl_shade_color(back_col, ridge_shade, ridge_spec);
            cyl_col = curl_over(lit_back, back_raw_cov, cyl_col);
            cyl_cov = max(cyl_cov, back_raw_cov);
        }

        if cyl_cov > 0.001 {
            let t = cyl_col * edge_aa;
            out = t + out * (1.0 - t.a);
        }

        return out;
    }

    // Region 3: flat side (d < 0) — flat uncurled page underneath, possibly covered by flipped flap.
    let flat_base = curl_sample_linear(mode == 1u, uv);
    let q_flap = p + n * (PI * r - 2.0 * d);
    let flap_cov = curl_rect_coverage(q_flap, flap_min_x, flap_max_x, h);

    // Drop shadow cast by the flipped paper flap onto the flat surface below.
    let flap_out = curl_rect_outside_dist(q_flap, leaf_min_x, leaf_max_x, h);
    let fs = clamp(1.0 - flap_out / flap_shadow_span, 0.0, 1.0);
    let flat_shade = (1.0 - 0.34 * shadow_strength * lift_factor * fs * fs) * spine_shade;
    var out = curl_shade_color(flat_base, flat_shade, 0.0);

    if flap_cov > 0.001 {
        let back_col = curl_back_sample(q_flap, safe_size, mode, back_bleed, back_tint);
        // Smoothly transition shading from the cylinder crease (0.78 at d == 0) out to flat (0.98).
        let crease_t = clamp((-d) / max(r * 0.9, 6.0), 0.0, 1.0);
        let flap_shade = mix(0.78, 0.98, crease_t) * mix(1.0, spine_shade, 0.5);
        // In single-page or spread mode, when r -> 0 (landed flat), remove flap dimming completely.
        let final_shade = mix(1.0, flap_shade, lift_factor);
        out = curl_over(curl_shade_color(back_col, final_shade, 0.0), flap_cov, out);
    }

    return out;
}
