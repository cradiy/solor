//! Provisioning profile CMS/XML decoding, bundle-ID matching, and `.xcent` entitlements synthesis
//! for physical iOS / iPadOS code signing (Apple TN2319).
use anyhow::{Context, Result, bail, ensure};
use std::{fmt::Write as _, fs, path::Path, process::Command};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PlistValue {
    Dict(Vec<(String, PlistValue)>),
    Array(Vec<PlistValue>),
    String(String),
    Bool(bool),
    Integer(i64),
    Real(String),
    Data(String),
    Date(String),
}

impl PlistValue {
    pub(crate) fn as_dict(&self) -> Option<&[(String, PlistValue)]> {
        match self {
            Self::Dict(entries) => Some(entries),
            _ => None,
        }
    }

    pub(crate) fn as_array(&self) -> Option<&[PlistValue]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

fn dict_get<'a>(entries: &'a [(String, PlistValue)], key: &str) -> Option<&'a PlistValue> {
    entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn dict_upsert(entries: &mut Vec<(String, PlistValue)>, key: String, value: PlistValue) {
    if let Some((_, existing)) = entries.iter_mut().find(|(k, _)| *k == key) {
        *existing = value;
    } else {
        entries.push((key, value));
    }
}

/// Prepares the concrete XML1 `.xcent` entitlements payload to pass to `codesign --entitlements`.
///
/// - When `provisioning_profile` is present and `entitlements_path` is `None`, extracts the
///   profile's base signing entitlements (`application-identifier`, `com.apple.developer.team-id`,
///   `get-task-allow`, `keychain-access-groups`, and `beta-reports-active` when `true`), narrowing
///   any wildcard App ID prefix (`<Prefix>.*`) to `<Prefix>.<bundle_id>` and verifying that
///   `bundle_id` is authorized by the profile.
/// - When both `provisioning_profile` and `entitlements_path` are present, expands Xcode
///   `$(AppIdentifierPrefix)`, `$(TeamIdentifierPrefix)`, and `$(CFBundleIdentifier)` placeholders
///   in the user's entitlements file, overlays its keys onto the profile's base entitlements, and
///   verifies the resulting `application-identifier` against the profile.
/// - When only `entitlements_path` is present (for example ad-hoc signing without a profile),
///   expands `$(CFBundleIdentifier)` and returns the normalized XML1 plist.
pub(crate) fn prepare_signing_entitlements(
    bundle_id: &str,
    provisioning_profile: Option<&Path>,
    entitlements_path: Option<&Path>,
) -> Result<Option<String>> {
    let profile_xml = provisioning_profile
        .map(decode_provisioning_profile_xml)
        .transpose()?;
    let user_xml = entitlements_path.map(read_entitlements_xml).transpose()?;
    resolve_signing_entitlements(bundle_id, profile_xml.as_deref(), user_xml.as_deref())
}

pub(crate) fn decode_provisioning_profile_xml(profile_path: &Path) -> Result<String> {
    let raw = fs::read(profile_path)
        .with_context(|| format!("reading provisioning profile at {}", profile_path.display()))?;

    if cfg!(target_os = "macos")
        && let Ok(output) = Command::new("/usr/bin/security")
            .args(["cms", "-D", "-i"])
            .arg(profile_path)
            .output()
        && output.status.success()
        && let Ok(xml) = String::from_utf8(output.stdout)
        && extract_embedded_plist_xml(xml.as_bytes()).is_some()
    {
        return Ok(xml);
    }

    if let Ok(output) = Command::new("/usr/bin/openssl")
        .args(["cms", "-verify", "-noverify", "-inform", "DER", "-in"])
        .arg(profile_path)
        .output()
        && output.status.success()
        && let Ok(xml) = String::from_utf8(output.stdout)
        && extract_embedded_plist_xml(xml.as_bytes()).is_some()
    {
        return Ok(xml);
    }

    if let Some(xml) = extract_embedded_plist_xml(&raw) {
        return Ok(xml);
    }

    bail!(
        "failed to decode CMS/XML plist from provisioning profile {}",
        profile_path.display()
    )
}

fn read_entitlements_xml(path: &Path) -> Result<String> {
    let raw = fs::read(path)
        .with_context(|| format!("reading entitlements plist at {}", path.display()))?;
    if raw.starts_with(b"bplist00") {
        let output = Command::new("/usr/bin/plutil")
            .args(["-convert", "xml1", "-o", "-"])
            .arg(path)
            .output()
            .with_context(|| {
                format!(
                    "converting binary entitlements plist {} via plutil",
                    path.display()
                )
            })?;
        ensure!(
            output.status.success(),
            "plutil failed to convert {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
        return String::from_utf8(output.stdout)
            .context("converted XML1 entitlements plist was not valid UTF-8");
    }
    String::from_utf8(raw)
        .with_context(|| format!("entitlements plist {} is not valid UTF-8", path.display()))
}

fn extract_embedded_plist_xml(bytes: &[u8]) -> Option<String> {
    const END_TAG: &[u8] = b"</plist>";
    let start = find_subslice(bytes, b"<?xml").or_else(|| find_subslice(bytes, b"<plist"))?;
    let rel_end = find_subslice(&bytes[start..], END_TAG)?;
    let slice = &bytes[start..start + rel_end + END_TAG.len()];
    std::str::from_utf8(slice).ok().map(str::to_owned)
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

pub(crate) fn resolve_signing_entitlements(
    bundle_id: &str,
    profile_xml: Option<&str>,
    user_entitlements_xml: Option<&str>,
) -> Result<Option<String>> {
    match (profile_xml, user_entitlements_xml) {
        (None, None) => Ok(None),
        (None, Some(user_xml)) => {
            let parsed =
                parse_plist_xml(user_xml).context("parsing `--entitlements` XML property list")?;
            let entries = parsed
                .as_dict()
                .context("`--entitlements` root plist value must be a `<dict>`")?;
            let mut expanded: Vec<(String, PlistValue)> = entries
                .iter()
                .map(|(k, v)| (k.clone(), expand_placeholders(v, "", "", bundle_id)))
                .collect();
            validate_no_wildcards(&expanded)?;
            Ok(Some(render_plist_xml(&PlistValue::Dict(std::mem::take(
                &mut expanded,
            )))))
        }
        (Some(prof_xml), user_opt) => {
            let prof_root = parse_plist_xml(prof_xml)
                .context("parsing provisioning profile XML property list")?;
            let prof_dict = prof_root
                .as_dict()
                .context("provisioning profile root plist value must be a `<dict>`")?;
            let ent_dict = dict_get(prof_dict, "Entitlements")
                .and_then(PlistValue::as_dict)
                .context("provisioning profile is missing an `Entitlements` dictionary")?;

            let profile_app_id = dict_get(ent_dict, "application-identifier")
                .and_then(PlistValue::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .context(
                    "provisioning profile `Entitlements` is missing `application-identifier`",
                )?;

            let app_id_prefix = extract_app_id_prefix(prof_dict, profile_app_id)?;
            let allowed_pattern = profile_app_id.strip_prefix(&app_id_prefix).with_context(|| {
                format!(
                    "provisioning profile `application-identifier` `{profile_app_id}` does not start with prefix `{app_id_prefix}`"
                )
            })?;

            ensure!(
                bundle_id_matches_pattern(bundle_id, allowed_pattern),
                "iOS bundle-id `{bundle_id}` does not match provisioning profile `application-identifier` `{profile_app_id}` (profile authorizes `{allowed_pattern}`); pass `--bundle-id` or set `[package.metadata.solor.ios].bundle-id` to match"
            );

            let team_id = dict_get(ent_dict, "com.apple.developer.team-id")
                .and_then(PlistValue::as_str)
                .or_else(|| {
                    dict_get(prof_dict, "TeamIdentifier")
                        .and_then(PlistValue::as_array)
                        .and_then(|arr| arr.first())
                        .and_then(PlistValue::as_str)
                })
                .unwrap_or_else(|| app_id_prefix.trim_end_matches('.'))
                .trim();
            let team_prefix = if team_id.is_empty() {
                String::new()
            } else {
                format!("{team_id}.")
            };
            let concrete_app_id = format!("{app_id_prefix}{bundle_id}");

            let mut out: Vec<(String, PlistValue)> = Vec::new();
            dict_upsert(
                &mut out,
                "application-identifier".into(),
                PlistValue::String(concrete_app_id.clone()),
            );
            if !team_id.is_empty() {
                dict_upsert(
                    &mut out,
                    "com.apple.developer.team-id".into(),
                    PlistValue::String(team_id.to_owned()),
                );
            }
            let get_task_allow = dict_get(ent_dict, "get-task-allow")
                .and_then(PlistValue::as_bool)
                .unwrap_or(false);
            dict_upsert(
                &mut out,
                "get-task-allow".into(),
                PlistValue::Bool(get_task_allow),
            );

            if let Some(groups) =
                dict_get(ent_dict, "keychain-access-groups").and_then(PlistValue::as_array)
            {
                let mut resolved_groups: Vec<PlistValue> = Vec::new();
                for item in groups {
                    let Some(raw_group) = item.as_str() else {
                        continue;
                    };
                    let expanded = expand_string_placeholders(
                        raw_group.trim(),
                        &app_id_prefix,
                        &team_prefix,
                        bundle_id,
                    );
                    let narrowed = narrow_wildcard_identifier(&expanded, &concrete_app_id);
                    if !narrowed.contains('*')
                        && !narrowed.is_empty()
                        && !resolved_groups
                            .iter()
                            .any(|existing| existing.as_str() == Some(narrowed.as_str()))
                    {
                        resolved_groups.push(PlistValue::String(narrowed));
                    }
                }
                if !resolved_groups.is_empty() {
                    dict_upsert(
                        &mut out,
                        "keychain-access-groups".into(),
                        PlistValue::Array(resolved_groups),
                    );
                }
            }

            if dict_get(ent_dict, "beta-reports-active").and_then(PlistValue::as_bool) == Some(true)
            {
                dict_upsert(
                    &mut out,
                    "beta-reports-active".into(),
                    PlistValue::Bool(true),
                );
            }

            if let Some(user_xml) = user_opt {
                let parsed = parse_plist_xml(user_xml)
                    .context("parsing `--entitlements` XML property list")?;
                let user_entries = parsed
                    .as_dict()
                    .context("`--entitlements` root plist value must be a `<dict>`")?;
                for (key, value) in user_entries {
                    let expanded =
                        expand_placeholders(value, &app_id_prefix, &team_prefix, bundle_id);
                    dict_upsert(&mut out, key.clone(), expanded);
                }
            }

            let final_app_id = dict_get(&out, "application-identifier")
                .and_then(PlistValue::as_str)
                .context("merged entitlements missing `application-identifier`")?;
            ensure!(
                final_app_id == concrete_app_id,
                "`--entitlements` specifies `application-identifier` `{final_app_id}`, which does not match resolved profile identifier `{concrete_app_id}`"
            );
            if !team_id.is_empty()
                && let Some(final_team) =
                    dict_get(&out, "com.apple.developer.team-id").and_then(PlistValue::as_str)
            {
                ensure!(
                    final_team == team_id,
                    "`--entitlements` specifies `com.apple.developer.team-id` `{final_team}`, which does not match provisioning profile team `{team_id}`"
                );
            }
            validate_no_wildcards(&out)?;

            Ok(Some(render_plist_xml(&PlistValue::Dict(out))))
        }
    }
}

fn extract_app_id_prefix(
    prof_dict: &[(String, PlistValue)],
    profile_app_id: &str,
) -> Result<String> {
    if let Some(prefix) = dict_get(prof_dict, "ApplicationIdentifierPrefix")
        .and_then(PlistValue::as_array)
        .and_then(|arr| arr.first())
        .and_then(PlistValue::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let normalized = format!("{}.", prefix.trim_end_matches('.'));
        if profile_app_id.starts_with(&normalized) {
            return Ok(normalized);
        }
    }
    let Some((prefix, _)) = profile_app_id.split_once('.') else {
        bail!(
            "provisioning profile `application-identifier` `{profile_app_id}` has no `<TeamPrefix>.` component"
        );
    };
    ensure!(
        !prefix.is_empty(),
        "provisioning profile `application-identifier` `{profile_app_id}` has an empty prefix"
    );
    Ok(format!("{prefix}."))
}

fn bundle_id_matches_pattern(bundle_id: &str, pattern: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if let Some(stem) = pattern.strip_suffix('*') {
        return bundle_id.starts_with(stem);
    }
    bundle_id == pattern
}

fn narrow_wildcard_identifier(candidate: &str, concrete_app_id: &str) -> String {
    if candidate == "*" {
        return concrete_app_id.to_owned();
    }
    if let Some(stem) = candidate.strip_suffix('*')
        && concrete_app_id.starts_with(stem)
    {
        return concrete_app_id.to_owned();
    }
    candidate.to_owned()
}

fn expand_string_placeholders(
    raw: &str,
    app_id_prefix: &str,
    team_prefix: &str,
    bundle_id: &str,
) -> String {
    let mut s = raw.replace("$(CFBundleIdentifier)", bundle_id);
    if !app_id_prefix.is_empty() {
        s = s.replace("$(AppIdentifierPrefix)", app_id_prefix);
    }
    if !team_prefix.is_empty() {
        s = s.replace("$(TeamIdentifierPrefix)", team_prefix);
    }
    s
}

fn expand_placeholders(
    value: &PlistValue,
    app_id_prefix: &str,
    team_prefix: &str,
    bundle_id: &str,
) -> PlistValue {
    match value {
        PlistValue::String(s) => PlistValue::String(expand_string_placeholders(
            s,
            app_id_prefix,
            team_prefix,
            bundle_id,
        )),
        PlistValue::Array(items) => PlistValue::Array(
            items
                .iter()
                .map(|v| expand_placeholders(v, app_id_prefix, team_prefix, bundle_id))
                .collect(),
        ),
        PlistValue::Dict(entries) => PlistValue::Dict(
            entries
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        expand_placeholders(v, app_id_prefix, team_prefix, bundle_id),
                    )
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

fn validate_no_wildcards(entries: &[(String, PlistValue)]) -> Result<()> {
    for key in [
        "application-identifier",
        "com.apple.developer.team-id",
        "keychain-access-groups",
        "com.apple.security.application-groups",
        "com.apple.developer.icloud-services",
    ] {
        if let Some(val) = dict_get(entries, key)
            && contains_wildcard_string(val)
        {
            bail!(
                "signed iOS app entitlements cannot contain wildcard `*` in `{key}` (Apple TN2319)"
            );
        }
    }
    if let Some(val) = dict_get(entries, "com.apple.developer.associated-domains")
        && contains_invalid_associated_domain(val)
    {
        bail!(
            "signed iOS app entitlements contain an invalid wildcard in `com.apple.developer.associated-domains` (only subdomain wildcards like `applinks:*.example.com` are valid)"
        );
    }
    Ok(())
}

fn contains_invalid_associated_domain(value: &PlistValue) -> bool {
    match value {
        PlistValue::String(s) => !is_valid_associated_domain_entry(s),
        PlistValue::Array(items) => items.iter().any(contains_invalid_associated_domain),
        PlistValue::Dict(entries) => entries
            .iter()
            .any(|(_, v)| contains_invalid_associated_domain(v)),
        _ => false,
    }
}

/// Validates a `com.apple.developer.associated-domains` string against Apple's rules:
/// concrete entries have no `*`, while subdomain wildcards must use `<service>:*.<registrable-domain>`
/// (optionally followed by `:port` or `?mode=...`). Bare `*` and `applinks:*` remain rejected.
fn is_valid_associated_domain_entry(raw: &str) -> bool {
    let trimmed = raw.trim();
    if !trimmed.contains('*') {
        return true;
    }
    let (without_query, query) = match trimmed.split_once('?') {
        Some((head, q)) => (head, Some(q)),
        None => (trimmed, None),
    };
    if query.is_some_and(|q| q.contains('*')) {
        return false;
    }
    let Some((service, host_port)) = without_query.split_once(':') else {
        return false;
    };
    if service.is_empty() || service.contains('*') {
        return false;
    }
    let host = match host_port.rsplit_once(':') {
        Some((h, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => host_port,
    };
    let Some(base_domain) = host.strip_prefix("*.") else {
        return false;
    };
    if base_domain.contains('*') {
        return false;
    }
    let labels: Vec<&str> = base_domain.split('.').collect();
    labels.len() >= 2 && labels.iter().all(|label| !label.is_empty())
}

fn contains_wildcard_string(value: &PlistValue) -> bool {
    match value {
        PlistValue::String(s) => s.contains('*'),
        PlistValue::Array(items) => items.iter().any(contains_wildcard_string),
        PlistValue::Dict(entries) => entries.iter().any(|(_, v)| contains_wildcard_string(v)),
        _ => false,
    }
}

pub(crate) fn render_plist_xml(root: &PlistValue) -> String {
    let mut out = String::new();
    let _ = writeln!(out, r#"<?xml version="1.0" encoding="UTF-8"?>"#);
    let _ = writeln!(
        out,
        r#"<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">"#
    );
    let _ = writeln!(out, r#"<plist version="1.0">"#);
    render_value(&mut out, root, 0);
    let _ = writeln!(out, "</plist>");
    out
}

fn render_value(out: &mut String, value: &PlistValue, depth: usize) {
    let indent = "  ".repeat(depth);
    match value {
        PlistValue::Dict(entries) => {
            if entries.is_empty() {
                let _ = writeln!(out, "{indent}<dict/>");
            } else {
                let _ = writeln!(out, "{indent}<dict>");
                let child_indent = "  ".repeat(depth + 1);
                for (k, v) in entries {
                    let _ = writeln!(out, "{child_indent}<key>{}</key>", super::xml_escape(k));
                    render_value(out, v, depth + 1);
                }
                let _ = writeln!(out, "{indent}</dict>");
            }
        }
        PlistValue::Array(items) => {
            if items.is_empty() {
                let _ = writeln!(out, "{indent}<array/>");
            } else {
                let _ = writeln!(out, "{indent}<array>");
                for item in items {
                    render_value(out, item, depth + 1);
                }
                let _ = writeln!(out, "{indent}</array>");
            }
        }
        PlistValue::String(s) => {
            let _ = writeln!(out, "{indent}<string>{}</string>", super::xml_escape(s));
        }
        PlistValue::Bool(true) => {
            let _ = writeln!(out, "{indent}<true/>");
        }
        PlistValue::Bool(false) => {
            let _ = writeln!(out, "{indent}<false/>");
        }
        PlistValue::Integer(n) => {
            let _ = writeln!(out, "{indent}<integer>{n}</integer>");
        }
        PlistValue::Real(r) => {
            let _ = writeln!(out, "{indent}<real>{}</real>", super::xml_escape(r));
        }
        PlistValue::Data(d) => {
            let _ = writeln!(out, "{indent}<data>{}</data>", super::xml_escape(d));
        }
        PlistValue::Date(d) => {
            let _ = writeln!(out, "{indent}<date>{}</date>", super::xml_escape(d));
        }
    }
}

pub(crate) fn parse_plist_xml(xml: &str) -> Result<PlistValue> {
    let stripped = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let mut parser = XmlPlistParser {
        src: stripped,
        pos: 0,
    };
    parser.skip_trivia()?;
    let (tag, self_closing) = parser.read_start_tag()?;
    ensure!(
        tag == "plist",
        "expected `<plist>` root tag, found `<{tag}>`"
    );
    ensure!(!self_closing, "`<plist/>` contains no root value");
    let value = parser.parse_value()?;
    parser.skip_trivia()?;
    parser.expect_end_tag("plist")?;
    Ok(value)
}

struct XmlPlistParser<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> XmlPlistParser<'a> {
    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn skip_trivia(&mut self) -> Result<()> {
        loop {
            let trimmed = self.rest().trim_start();
            self.pos = self.src.len() - trimmed.len();
            let r = self.rest();
            if r.starts_with("<?") {
                let end = r
                    .find("?>")
                    .context("unterminated XML processing instruction")?;
                self.pos += end + 2;
            } else if r.starts_with("<!--") {
                let end = r.find("-->").context("unterminated XML comment")?;
                self.pos += end + 3;
            } else if r.starts_with("<!DOCTYPE") || r.starts_with("<!doctype") {
                self.skip_doctype()?;
            } else {
                break;
            }
        }
        Ok(())
    }

    fn skip_doctype(&mut self) -> Result<()> {
        let bytes = self.rest().as_bytes();
        let mut i = 0;
        let mut bracket_depth = 0_usize;
        let mut quote: Option<u8> = None;
        while i < bytes.len() {
            let b = bytes[i];
            if let Some(q) = quote {
                if b == q {
                    quote = None;
                }
            } else {
                match b {
                    b'"' | b'\'' => quote = Some(b),
                    b'[' => bracket_depth += 1,
                    b']' => bracket_depth = bracket_depth.saturating_sub(1),
                    b'>' if bracket_depth == 0 => {
                        self.pos += i + 1;
                        return Ok(());
                    }
                    _ => {}
                }
            }
            i += 1;
        }
        bail!("unterminated XML DOCTYPE declaration")
    }

    fn read_start_tag(&mut self) -> Result<(&'a str, bool)> {
        self.skip_trivia()?;
        let r = self.rest();
        ensure!(
            r.starts_with('<') && !r.starts_with("</"),
            "expected XML start tag"
        );
        let close = r.find('>').context("unterminated XML tag")?;
        let inner = r[1..close].trim();
        let self_closing = inner.ends_with('/');
        let inner = inner.strip_suffix('/').unwrap_or(inner).trim();
        let name = inner.split_whitespace().next().unwrap_or("");
        ensure!(!name.is_empty(), "empty XML tag name");
        self.pos += close + 1;
        Ok((name, self_closing))
    }

    fn expect_end_tag(&mut self, expected: &str) -> Result<()> {
        self.skip_trivia()?;
        let r = self.rest();
        let prefix = format!("</{expected}");
        ensure!(
            r.starts_with(&prefix),
            "expected `</{expected}>`, found `{}`",
            r.chars().take(24).collect::<String>()
        );
        let close = r.find('>').context("unterminated XML closing tag")?;
        ensure!(
            r[prefix.len()..close].trim().is_empty(),
            "malformed closing tag `</{expected}>`"
        );
        self.pos += close + 1;
        Ok(())
    }

    fn read_text_until_end_tag(&mut self, tag: &str) -> Result<String> {
        let mut out = String::new();
        let end_pat = format!("</{tag}");
        loop {
            let r = self.rest();
            if r.is_empty() {
                bail!("unterminated `<{tag}>` element");
            }
            if r.starts_with(&end_pat) {
                let after = &r[end_pat.len()..];
                if after.starts_with('>') || after.starts_with(char::is_whitespace) {
                    let close = r.find('>').context("unterminated XML closing tag")?;
                    self.pos += close + 1;
                    return Ok(out);
                }
            }
            if let Some(after_cdata) = r.strip_prefix("<![CDATA[") {
                let end = after_cdata
                    .find("]]>")
                    .context("unterminated XML CDATA section")?;
                out.push_str(&after_cdata[..end]);
                self.pos += 9 + end + 3;
                continue;
            }
            if r.starts_with("<!--") {
                let end = r.find("-->").context("unterminated XML comment")?;
                self.pos += end + 3;
                continue;
            }
            let next_special = r.find(['<', '&']).unwrap_or(r.len());
            if next_special > 0 {
                out.push_str(&r[..next_special]);
                self.pos += next_special;
                continue;
            }
            if r.starts_with('&') {
                let semi = r.find(';').context("unterminated XML entity reference")?;
                let entity = &r[1..semi];
                out.push(unescape_xml_entity(entity)?);
                self.pos += semi + 1;
            } else {
                bail!("unexpected nested tag inside `<{tag}>` text element");
            }
        }
    }

    fn parse_value(&mut self) -> Result<PlistValue> {
        let (tag, self_closing) = self.read_start_tag()?;
        match tag {
            "dict" => {
                if self_closing {
                    return Ok(PlistValue::Dict(Vec::new()));
                }
                let mut entries = Vec::new();
                loop {
                    self.skip_trivia()?;
                    if self.rest().starts_with("</dict") {
                        self.expect_end_tag("dict")?;
                        return Ok(PlistValue::Dict(entries));
                    }
                    let (key_tag, key_empty) = self.read_start_tag()?;
                    ensure!(
                        key_tag == "key",
                        "expected `<key>` inside `<dict>`, found `<{key_tag}>`"
                    );
                    let key = if key_empty {
                        String::new()
                    } else {
                        self.read_text_until_end_tag("key")?
                    };
                    let val = self.parse_value()?;
                    entries.push((key, val));
                }
            }
            "array" => {
                if self_closing {
                    return Ok(PlistValue::Array(Vec::new()));
                }
                let mut items = Vec::new();
                loop {
                    self.skip_trivia()?;
                    if self.rest().starts_with("</array") {
                        self.expect_end_tag("array")?;
                        return Ok(PlistValue::Array(items));
                    }
                    items.push(self.parse_value()?);
                }
            }
            "string" => {
                let s = if self_closing {
                    String::new()
                } else {
                    self.read_text_until_end_tag("string")?
                };
                Ok(PlistValue::String(s))
            }
            "true" => {
                if !self_closing {
                    self.expect_end_tag("true")?;
                }
                Ok(PlistValue::Bool(true))
            }
            "false" => {
                if !self_closing {
                    self.expect_end_tag("false")?;
                }
                Ok(PlistValue::Bool(false))
            }
            "integer" => {
                ensure!(!self_closing, "empty `<integer/>` in plist");
                let text = self.read_text_until_end_tag("integer")?;
                let num = text
                    .trim()
                    .parse::<i64>()
                    .with_context(|| format!("invalid plist `<integer>`: `{}`", text.trim()))?;
                Ok(PlistValue::Integer(num))
            }
            "real" => {
                ensure!(!self_closing, "empty `<real/>` in plist");
                let text = self.read_text_until_end_tag("real")?;
                Ok(PlistValue::Real(text.trim().to_owned()))
            }
            "data" => {
                let text = if self_closing {
                    String::new()
                } else {
                    self.read_text_until_end_tag("data")?
                };
                Ok(PlistValue::Data(text.trim().to_owned()))
            }
            "date" => {
                let text = if self_closing {
                    String::new()
                } else {
                    self.read_text_until_end_tag("date")?
                };
                Ok(PlistValue::Date(text.trim().to_owned()))
            }
            other => bail!("unsupported XML plist element `<{other}>`"),
        }
    }
}

fn unescape_xml_entity(entity: &str) -> Result<char> {
    match entity {
        "amp" => Ok('&'),
        "lt" => Ok('<'),
        "gt" => Ok('>'),
        "quot" => Ok('"'),
        "apos" => Ok('\''),
        _ if entity.starts_with("#x") || entity.starts_with("#X") => {
            let code = u32::from_str_radix(&entity[2..], 16)
                .with_context(|| format!("invalid hex XML character reference `&{entity};`"))?;
            char::from_u32(code)
                .with_context(|| format!("out-of-range XML character reference `&{entity};`"))
        }
        _ if let Some(dec) = entity.strip_prefix('#') => {
            let code = dec
                .parse::<u32>()
                .with_context(|| format!("invalid decimal XML character reference `&{entity};`"))?;
            char::from_u32(code)
                .with_context(|| format!("out-of-range XML character reference `&{entity};`"))
        }
        _ => bail!("unknown XML entity `&{entity};`"),
    }
}
