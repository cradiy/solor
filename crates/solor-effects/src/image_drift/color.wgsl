fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let inset=min(previous_texel_size()*0.5,vec2f(0.5));
    let source=sample_previous_linear(clamp(uv,inset,1.-inset));
    let rgb=source.rgb/max(source.a,0.000001);
    let gray=dot(rgb,vec3f(0.2125,0.7154,0.0721));
    let adjusted=((gray+(rgb-gray)*params.y-0.5)*params.z+0.5)*params.x;
    let base=clamp(clamp(adjusted*source.a,vec3f(0.),vec3f(1.))+1.-source.a,vec3f(0.),vec3f(1.));
    let noise=fract(52.9829189*fract(dot(floor(uv/layer_texel_size()),vec2f(0.06711056,0.00583715))))-0.5;
    return vec4f(base*0.475+0.05+noise*params.w/255.,1.);
}
