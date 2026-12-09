// RG store the integer offset; B holds four fractional bits for each axis.
// A distinguishes a valid seed from the transparent sampling border.
fn encode_seed(delta: vec2f) -> vec4f {
    let fixed = round(delta * 16.);
    let whole = floor(fixed / 16.);
    let fraction = fixed - whole * 16.;
    return vec4f(whole + 128., fraction.x + 16. * fraction.y, 255.) / 255.;
}

fn decode_seed(seed: vec4f) -> vec2f {
    let b = u32(round(seed.b * 255.));
    return round(seed.rg * 255.) - 128. + vec2f(f32(b & 15u), f32(b >> 4u)) / 16.;
}
