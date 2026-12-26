use anyhow::Result;
use solor::SvgAsset;
use std::fmt::Write;

pub fn planet([light, mid, dark]: [u32; 3], index: usize) -> Result<SvgAsset> {
    let tilt = [-19, 24, -38, 12, -10, 42, -30, 28][index];
    let rings = matches!(index, 0 | 4 | 7);
    let mut scene = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 280 220">
    <defs>
      <radialGradient id="body" cx=".22" cy=".14" r=".88">
        <stop stop-color="#{light:06x}"/><stop offset=".56" stop-color="#{mid:06x}"/>
        <stop offset="1" stop-color="#{dark:06x}"/>
      </radialGradient>
      <radialGradient id="shade" cx=".29" cy=".26" r=".77">
        <stop offset=".28" stop-color="#04031c" stop-opacity="0"/>
        <stop offset=".92" stop-color="#060621" stop-opacity=".74"/>
        <stop offset="1" stop-color="#{mid:06x}" stop-opacity=".3"/>
      </radialGradient>
      <linearGradient id="dust">
        <stop stop-color="#{mid:06x}"/><stop offset=".4" stop-color="#{light:06x}"/>
        <stop offset="1" stop-color="#{mid:06x}"/>
      </linearGradient>
      <clipPath id="disc"><circle r="82"/></clipPath>
    </defs>
    <g transform="translate(140 110) rotate({tilt})">
    <circle r="82" fill="url(#body)"/>
    <g clip-path="url(#disc)">"##
    );
    if index % 3 == 2 {
        for (x, y, r) in [
            (-42, -26, 21),
            (19, -49, 9),
            (18, 31, 30),
            (-51, 25, 7),
            (49, -15, 13),
            (-19, 3, 6),
        ] {
            write!(
                scene,
                r##"<circle cx="{x}" cy="{y}" r="{r}" fill="#{dark:06x}" fill-opacity=".36" stroke="#{light:06x}" stroke-opacity=".4"/>"##
            )?;
        }
    } else {
        for i in 0..24 {
            let y = i as i32 * 8 - 94;
            let bend = (i * 11 + index * 9) % 27;
            let color = [light, dark, mid, light, mid][i % 5];
            let width = [3, 1, 14, 6, 2, 9, 1][i % 7];
            write!(
                scene,
                r##"<path d="M-90 {y} q45 {bend} 95 12 t90 -8" fill="none" stroke="#{color:06x}" stroke-opacity=".35" stroke-width="{width}"/>"##
            )?;
        }
    }
    scene.push_str(r##"</g><circle r="82" fill="url(#shade)"/>"##);
    if rings {
        for (r, h, w) in [
            (96, 21, 1),
            (108, 24, 7),
            (119, 27, 12),
            (130, 30, 2),
            (136, 32, 1),
        ] {
            write!(
                scene,
                r##"<path d="M-82 -14 Q-{r} -11 -{r} 0 a{r} {h} 0 0 0 {} 0 Q{r} -11 82 -14" fill="none" stroke="url(#dust)" stroke-width="{w}" stroke-opacity=".84"/>"##,
                r * 2
            )?;
        }
    }
    scene.push_str("</g></svg>");
    SvgAsset::from_bytes(scene.as_bytes())
}

pub fn sky() -> Result<SvgAsset> {
    let mut scene = String::from(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 340 208">
    <defs><radialGradient id="air" cx=".5" cy=".5" r=".51">
      <stop stop-color="#54477f"/><stop offset="1" stop-color="#191931"/>
    </radialGradient></defs>
    <rect width="340" height="208" rx="24" fill="url(#air)"/>
    <g stroke="#d6caff" stroke-opacity=".17" fill="none" transform="rotate(-23 170 104)">
      <ellipse cx="170" cy="104" rx="157" ry="48"/><ellipse cx="170" cy="104" rx="175" ry="65"/>
    </g>"##,
    );
    for i in 1..92 {
        let x = 15 + (i * 97) % 310;
        let y = 12 + (i * i * 17) % 184;
        let r = if i % 11 == 0 { 1.45 } else { 0.65 };
        write!(
            scene,
            r##"<circle cx="{x}" cy="{y}" r="{r}" fill="#efeaff" opacity=".72"/>"##
        )?;
    }
    scene.push_str("</svg>");
    SvgAsset::from_bytes(scene.as_bytes())
}
