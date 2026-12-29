use anyhow::{Context, Result, ensure};

const BEFORE: &str = "<html><body><!--StartFragment-->";
const AFTER: &str = "<!--EndFragment--></body></html>";

pub(super) fn encode(fragment: &[u8]) -> Result<String> {
    let fragment = std::str::from_utf8(fragment)?;
    ensure!(!fragment.contains('\0'), "clipboard HTML contains NUL");
    let header = |start: usize| {
        let first = start + BEFORE.len();
        let last = first + fragment.len();
        let end = last + AFTER.len();
        format!(
            "Version:1.0\r\nStartHTML:{start:010}\r\nEndHTML:{end:010}\r\n\
             StartFragment:{first:010}\r\nEndFragment:{last:010}\r\n"
        )
    };
    let start = header(0).len();
    let mut html = header(start);
    ensure!(html.len() == start, "clipboard HTML offset overflow");
    html.reserve(BEFORE.len() + fragment.len() + AFTER.len() + 1);
    html.push_str(BEFORE);
    html.push_str(fragment);
    html.push_str(AFTER);
    html.push('\0');
    Ok(html)
}

pub(super) fn fragment(bytes: &[u8]) -> Result<&[u8]> {
    let mut start = None;
    let mut end = None;
    for line in bytes.split(|b| matches!(b, b'\r' | b'\n')) {
        if line.is_empty() {
            continue;
        }
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            break;
        };
        let offset = match &line[..colon] {
            b"StartFragment" => &mut start,
            b"EndFragment" => &mut end,
            _ => continue,
        };
        *offset = Some(
            std::str::from_utf8(&line[colon + 1..])?
                .trim()
                .parse::<usize>()?,
        );
        if let (Some(first), Some(last)) = (start, end) {
            let fragment = bytes
                .get(first..last)
                .context("invalid clipboard HTML offsets")?;
            std::str::from_utf8(fragment)?;
            return Ok(fragment);
        }
    }
    anyhow::bail!("missing clipboard HTML fragment offsets")
}
