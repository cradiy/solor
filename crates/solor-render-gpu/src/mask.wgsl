fn solor_paint(local: vec2f, size: vec2f, q: solor_Quad) -> vec4f {
    var coverage: f32;
    if q.ramp.w < 0. {
        // A scaled mask stores a texel transform and clamp bounds within its atlas page.
        let tile = solor_stops[u32(q.ramp.x)];
        let texel = clamp(tile.color.xy + local * tile.color.zw, tile.segment.xy, tile.segment.zw);
        coverage = textureSampleLevel(solor_bitmap, solor_bitmap_sampler,
            texel / vec2f(textureDimensions(solor_bitmap)), 0.).r;
    } else {
        coverage = textureLoad(solor_bitmap, vec2i(floor(q.ramp.xy + local)), 0).r;
    }
    var ink = q.params;
    if q.ramp.z != 0. {
        let paint_box = solor_stops[u32(q.ramp.z)];
        let bounds = paint_box.color;
        let point = (q.rect.xy + local) / abs(q.ramp.w) - bounds.xy;
        ink = solor_foreground(point, bounds.zw, q, paint_box.segment);
    }
    return vec4f(ink.rgb, clamp(ink.a, 0., 1.) * coverage);
}
