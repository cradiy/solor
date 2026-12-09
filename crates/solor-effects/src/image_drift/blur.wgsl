fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let d=params.x/size;
    let inset=min(previous_texel_size()*0.5,vec2f(0.5));
    let diagonal=vec2f(d.x,-d.y);
    let mean=0.25*(sample_previous_linear(clamp(uv+d,inset,1.-inset))
        + sample_previous_linear(clamp(uv-d,inset,1.-inset))
        + sample_previous_linear(clamp(uv+diagonal,inset,1.-inset))
        + sample_previous_linear(clamp(uv-diagonal,inset,1.-inset)));
    // Decorrelate rounding across passes before the final contrast adjustment.
    let pixel=floor(uv/output_texel_size())+params.x;
    let noise=fract(52.9829189*fract(dot(pixel,vec2f(0.06711056,0.00583715))))-0.5;
    let delta=noise*params.y/255.;
    let alpha=clamp(mean.a+delta,0.,1.);
    return vec4f(clamp(mean.rgb+delta,vec3f(0.),vec3f(alpha)),alpha);
}
