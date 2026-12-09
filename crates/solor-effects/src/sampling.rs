/// Samples premultiplied RGBA8 at pixel-center coordinates with a transparent border.
pub(crate) fn linear(
    source: &[[u8; 4]],
    width: usize,
    height: usize,
    sx: f32,
    sy: f32,
) -> [f32; 4] {
    let at = |x: i64, y: i64| {
        if (0..width as i64).contains(&x) && (0..height as i64).contains(&y) {
            source[y as usize * width + x as usize]
        } else {
            [0; 4]
        }
    };
    if !(sx > -1. && sy > -1. && sx < width as f32 && sy < height as f32) {
        return [0.; 4];
    }
    let (left, top) = (sx.floor() as i64, sy.floor() as i64);
    let (fx, fy) = (sx - left as f32, sy - top as f32);
    let [a, b, c, d] = [
        at(left, top),
        at(left + 1, top),
        at(left, top + 1),
        at(left + 1, top + 1),
    ];
    std::array::from_fn(|i| {
        let upper = f32::from(a[i]) * (1. - fx) + f32::from(b[i]) * fx;
        let lower = f32::from(c[i]) * (1. - fx) + f32::from(d[i]) * fx;
        upper * (1. - fy) + lower * fy
    })
}
