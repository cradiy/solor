struct Camera {
    projection: mat4x4f,
    inverse: mat4x4f,
    eye: vec4f,
}
@group(0) @binding(0) var<uniform> camera: Camera;

struct Vertex {
    @builtin(position) clip: vec4f,
    @location(0) point: vec3f,
    @location(1) tint: vec4f,
    @location(2) @interpolate(flat) kind: f32,
}

@vertex fn vs(@location(0) vertex: vec3f, @location(2) data: vec2f, @location(3) tint: vec4f) -> Vertex {
    var out: Vertex;
    out.point = vertex.xyz;
    out.clip = camera.projection * vec4f(out.point, 1.);
    if data.x == 2. {
        out.clip = vec4f(vertex.xy, 1., 1.);
        let near = camera.inverse * vec4f(vertex.xy, 0.5, 1.);
        out.point = near.xyz / near.w;
    }
    out.tint = vec4f(tint.rgb, data.y);
    out.kind = data.x;
    return out;
}

fn hash(p: vec2f) -> f32 {
    var q = fract(p.xyx * vec3f(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn noise(p: vec2f) -> f32 {
    let q = floor(p);
    let u = smoothstep(vec2f(0.),vec2f(1.), fract(p));
    return mix(mix(hash(q),hash(q+vec2f(1,0)),u.x),
               mix(hash(q+vec2f(0,1)),hash(q+1.),u.x),u.y);
}

const SUN = vec3f(-0.19,0.084,-0.978);
const GOLD = vec3f(1.,0.58,0.27);
const HORIZON = vec3f(1.,0.645,0.51);
const LENS = vec3f(-0.52,4.77,-0.28);

fn sky(d: vec3f, t: f32) -> vec3f {
    let a = length(d-SUN);
    var col = mix(HORIZON,vec3f(0.29,0.235,0.51),smoothstep(0.,0.175,d.y));
    col += GOLD * 0.6 * exp(-6.*a);
    col = mix(vec3f(1.,0.98,0.78),col,smoothstep(0.039,0.041,a));
    let uv = vec2f(d.x+0.3*d.z, d.y);
    let p = uv*vec2f(6.,68.)+vec2f(t*0.025,0.);
    let clouds = noise(p)*0.68 + noise(2.4*p)*0.32;
    col = mix(col,vec3f(1.,0.78,0.65),smoothstep(0.56,0.87,clouds)*0.53);
    for(var i = 0.; i<3.; i+=1.) {
        let x = d.xz*11.+i*27.;
        let h = (noise(x)*0.047+noise(x*4.)*0.009)*(1.-i*0.28);
        if d.y < h {
            col = mix(vec3f(0.66,0.405,0.505),vec3f(0.34,0.275,0.427),i*0.49);
        }
    }
    return mix(vec3f(0.49,0.365,0.50),col,smoothstep(-0.008,0.006,d.y));
}

fn sea(p: vec2f, d: vec3f, t: f32) -> vec3f {
    let dist = length(p);
    let uv = p*vec2f(1.6,5.6);
    let n = noise(uv + vec2f(t*0.53,t*0.85));
    let ripple = noise(uv*2.8 + vec2f(n*2.,-t));
    let w = mix(n*0.6+ripple*0.4,0.5,smoothstep(10.,40.,dist));
    let rim = dist+0.45*w + 0.07*sin(dist*9.-t*2.);
    let far = smoothstep(8.,80.,dist);
    var col = mix(vec3f(0.065,0.24,0.36),vec3f(0.15,0.61,0.69),w);
    col = mix(col,vec3f(0.56,0.39,0.51),smoothstep(5.,40.,dist));
    col += vec3f(0.,0.16,0.12)*(1.-smoothstep(3.,6.,dist));
    col *= 0.46+0.54*smoothstep(3.6,4.8,rim);
    let surf = 1.-smoothstep(0.02,0.1,abs(rim-3.91));
    col += vec3f(0.54,0.82,0.78)*(surf*0.7+smoothstep(0.73,0.81,w)*0.61)*(1.-far);
    let reflection = abs(dot(normalize(d.xz),vec2f(SUN.z,-SUN.x)));
    let shine = exp(-reflection*(11.+abs(d.y)*24.))*smoothstep(-0.3,0.8,dot(d,SUN));
    col += GOLD*(0.26+smoothstep(0.42,0.65,w)*1.55)*shine;
    return mix(col,vec3f(0.49,0.365,0.50),far*0.85);
}

@fragment fn fs(in: Vertex) -> @location(0) vec4f {
    let p = in.point;
    let d = normalize(p - camera.eye.xyz);
    let normal = normalize(cross(dpdy(p), dpdx(p)));
    let t = camera.eye.w;
    var col: vec3f;
    if in.kind == 2. {
        col = sky(d, t);
    } else if in.kind == 1. {
        col = sea(p.xz, d, t);
    } else {
        let diffuse = max(0.,dot(normal,normalize(vec3f(-0.72,0.48,0.5))));
        let edge = max(0.,dot(normal,normalize(SUN+vec3f(0.,0.4,0.))));
        col = in.tint.rgb*(vec3f(0.53,0.56,0.74)+vec3f(0.59,0.42,0.29)*diffuse);
        col += GOLD * edge * (0.24+0.58*pow(1.-abs(dot(normal,d)),3.));
        col *= 0.54+0.46*smoothstep(0.,0.84,p.y);
        if abs(p.y-1.14)<0.005 {
            let tower = length((p.xz-LENS.xz-vec2f(0.12,0.35))*vec2f(1.,0.7))-0.76;
            let house = abs(p.xz-vec2f(1.19,0.53))-vec2f(0.73,0.56);
            let occlusion = smoothstep(-0.1,0.42,min(tower,max(house.x,house.y)));
            col *= mix(vec3f(0.51,0.56,0.7),vec3f(1.),occlusion);
        }
        col = mix(col,vec3f(1.,0.83,0.39),in.tint.a);
    }
    let axis = vec3f(cos(t),0.,sin(t));
    let to_light = LENS-camera.eye.xyz;
    let distance = length(cross(to_light,d));
    if dot(to_light,d)>0. && (in.kind==2. || length(p-camera.eye.xyz)>length(to_light)-0.48) {
        let beam = abs(dot(d,axis));
        col += GOLD*(0.35+beam*beam)*exp(-distance*2.3);
    }
    // Intersect the viewing ray with the rotating shaft of light.
    let along = dot(d,axis);
    let depth = (dot(to_light,d)-dot(to_light,axis)*along)/max(0.001,1.-along*along);
    if depth > 0. && (in.kind==2. || depth < length(p-camera.eye.xyz)) {
        let v = depth*d-to_light;
        let reach = dot(v,axis);
        let radius = 0.08+0.075*abs(reach);
        let strength = (1.-smoothstep(0.3*radius,radius,length(v-axis*reach)))*exp(-abs(reach)*0.35);
        col += GOLD*strength*0.43;
    }
    return vec4f(col,1.);
}
