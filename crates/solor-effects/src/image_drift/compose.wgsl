fn rotate(p: vec2f, angle: f32) -> vec2f {
    let c = cos(angle);
    let s = sin(angle);
    return vec2f(c*p.x-s*p.y, s*p.x+c*p.y);
}

fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let adaptive = params.z > 0.5;
    let p = uv - 0.5;
    let pixel = p * size;
    let r = max(0., 1.-length(pixel)/900.);
    let angle = -3.25*r*r;
    let limit = max(size*0.5-0.5, vec2f(0.));
    let field = select(clamp(rotate(pixel,angle),-limit,limit)/size.x, rotate(p,angle), adaptive);
    let speeds = vec4f(0.09,-0.24,0.18,-0.12);
    let widths = vec4f(1.25,0.8,0.5,0.25);
    let inset = min(layer_texel_size()*0.5,vec2f(0.5));
    var result = vec4f(0.);
    for (var i=0u;i<4u;i++) {
        let phase = params.x*speeds[i];
        var center = vec2f(0.);
        if i==1u { center=vec2f(-0.1,-0.1*select(size.y/size.x,1.,adaptive)); }
        if i>=2u { center=rotate(vec2f(0.25,0.),-phase*0.75)+select(0.,0.05,i==3u); }
        var at=rotate(field-center,-phase)/widths[i]+0.5;
        var alpha=1.;
        if adaptive && i==0u {
            at=1.-abs(fract(at*0.5)*2.-1.);
        } else {
            if any(at<vec2f(0.)) || any(at>vec2f(1.)) { continue; }
            if adaptive { let e=abs(at*2.-1.); alpha=1.-smoothstep(0.7,1.,max(e.x,e.y)); }
        }
        at=clamp(at,inset,1.-inset);
        var layer=sample_first_linear(at);
        if params.y<1. { layer=mix(sample_second_linear(at),layer,params.y); }
        layer*=alpha;
        result=layer+result*(1.-layer.a);
    }
    return result;
}
