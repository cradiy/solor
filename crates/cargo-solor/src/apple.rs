use anyhow::{Result, ensure};

pub(super) fn validate_bundle_id(id: &str) -> Result<()> {
    ensure!(
        !id.is_empty()
            && id.contains('.')
            && id.split('.').all(|segment| {
                !segment.is_empty()
                    && segment
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-')
            }),
        "invalid Apple bundle-id `{id}`; expected reverse-DNS identifier using ASCII letters, digits, hyphens, and dots"
    );
    Ok(())
}

pub(super) fn default_bundle_id(package_name: &str, target_name: &str) -> String {
    let pkg = sanitize_bundle_segment(package_name);
    let tgt = sanitize_bundle_segment(target_name);
    if pkg == tgt {
        format!("dev.solor.{pkg}")
    } else {
        format!("dev.solor.{pkg}.{tgt}")
    }
}

fn sanitize_bundle_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "app".to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub(super) fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}
