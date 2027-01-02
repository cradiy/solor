use super::{App, Format, Settings};
use crate::{
    associations::{valid_mime_type, valid_scheme},
    desktop::metadata::source_path,
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub(super) struct Locale {
    name: Option<String>,
    generic_name: Option<String>,
    comment: Option<String>,
    keywords: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(super) struct Action {
    id: String,
    name: String,
    icon: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    localized_names: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum Extra {
    Text(String),
    Bool(bool),
    List(Vec<String>),
}

pub(super) fn resolve(app: &App<'_>, settings: &Settings) -> Result<(String, Option<String>)> {
    let (entry, icon) = if let Some(file) = &settings.desktop_file {
        let path = source_path(&app.root, file).context("locating desktop-file")?;
        ensure!(
            path.is_file(),
            "expected a regular file: {}",
            path.display()
        );
        let entry = fs::read_to_string(&path)
            .with_context(|| format!("reading desktop-file {}", file.display()))?;
        let icon = main_icon(&entry)
            .with_context(|| format!("checking desktop-file {}", file.display()))?
            .map(str::to_owned);
        (entry, icon)
    } else {
        let icon = settings
            .icon_name
            .as_deref()
            .unwrap_or(if app.icon.is_some() {
                &app.id
            } else {
                "application-x-executable"
            });
        (generate(app, settings, icon)?, Some(icon.to_owned()))
    };
    let icon = icon.filter(|name| !name.starts_with('/'));
    ensure!(
        icon.is_some() || !app.formats.contains(&Format::Appimage),
        "AppImage requires an icon name in the main Icon field"
    );
    if let Some(name) = &icon
        && app.icon.is_some()
    {
        ensure!(
            name.chars()
                .all(|c| c.is_alphanumeric() || "._-+".contains(c))
                && !name.ends_with(".svg")
                && !name.ends_with(".png"),
            "expected an Icon name without a path or extension, got {name:?}"
        );
    }
    Ok((entry, icon))
}

fn main_icon(entry: &str) -> Result<Option<&str>> {
    let mut lines = entry
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    ensure!(
        !entry.contains('\0') && lines.next() == Some("[Desktop Entry]"),
        "expected a [Desktop Entry] group"
    );
    // Action groups can define their own Name, Exec and Icon.
    let fields = lines
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.split_once('='));
    let get = |key: &str| {
        fields
            .clone()
            .find(|(name, _)| name.trim() == key)
            .map(|(_, value)| value.trim())
            .filter(|value| !value.is_empty())
    };
    ensure!(
        get("Type") == Some("Application"),
        "expected Type=Application"
    );
    ensure!(get("Name").is_some(), "missing application Name");
    ensure!(
        get("Exec").is_some() || get("DBusActivatable") == Some("true"),
        "missing application Exec or DBusActivatable=true"
    );
    Ok(get("Icon"))
}

fn generate(app: &App<'_>, settings: &Settings, icon: &str) -> Result<String> {
    let mut out = String::from("[Desktop Entry]\nType=Application\n");
    text(&mut out, "Name", &app.name)?;
    text(
        &mut out,
        "Comment",
        settings.comment.as_deref().unwrap_or(&app.summary),
    )?;
    exec(&mut out, app, &settings.args)?;
    text(&mut out, "Icon", icon)?;
    writeln!(out, "Terminal={}", settings.terminal)?;
    if settings.categories.is_empty() {
        out.push_str("Categories=Utility;\n");
    } else {
        for category in &settings.categories {
            ensure!(
                valid_key(category),
                "invalid desktop category: {category:?}"
            );
        }
        list(&mut out, "Categories", &settings.categories)?;
    }
    for (key, value) in [
        ("GenericName", &settings.generic_name),
        ("TryExec", &settings.try_exec),
        ("Path", &settings.working_directory),
        ("StartupWMClass", &settings.startup_wm_class),
    ] {
        if let Some(value) = value {
            text(&mut out, key, value)?;
        }
    }
    for (key, value) in [
        ("StartupNotify", settings.startup_notify),
        ("NoDisplay", settings.no_display),
        ("DBusActivatable", settings.dbus_activatable),
        ("PrefersNonDefaultGPU", settings.prefers_non_default_gpu),
        ("SingleMainWindow", settings.single_main_window),
    ] {
        if let Some(value) = value {
            writeln!(out, "{key}={value}")?;
        }
    }
    ensure!(
        settings.only_show_in.is_empty() || settings.not_show_in.is_empty(),
        "choose either only-show-in or not-show-in"
    );
    list(&mut out, "OnlyShowIn", &settings.only_show_in)?;
    list(&mut out, "NotShowIn", &settings.not_show_in)?;
    keywords(&mut out, "Keywords", &settings.keywords)?;
    list(&mut out, "MimeType", &mime_types(settings)?)?;

    for (locale, values) in &settings.locales {
        check_locale(locale)?;
        ensure!(
            values.generic_name.is_none() || settings.generic_name.is_some(),
            "localized generic-name requires a default generic-name"
        );
        ensure!(
            values.keywords.is_empty() || !settings.keywords.is_empty(),
            "localized keywords require default keywords"
        );
        for (key, value) in [
            ("Name", &values.name),
            ("GenericName", &values.generic_name),
            ("Comment", &values.comment),
        ] {
            if let Some(value) = value {
                text(&mut out, &format!("{key}[{locale}]"), value)?;
            }
        }
        keywords(&mut out, &format!("Keywords[{locale}]"), &values.keywords)?;
    }
    for (key, value) in &settings.desktop_keys {
        ensure!(
            key.strip_prefix("X-").is_some_and(valid_key),
            "desktop-keys requires X- extension names, got {key:?}"
        );
        match value {
            Extra::Text(value) => text(&mut out, key, value)?,
            Extra::Bool(value) => writeln!(out, "{key}={value}")?,
            Extra::List(values) => list(&mut out, key, values)?,
        }
    }
    write_actions(&mut out, app, &settings.actions)?;
    Ok(out)
}

fn write_actions(out: &mut String, app: &App<'_>, actions: &[Action]) -> Result<()> {
    if actions.is_empty() {
        return Ok(());
    }
    out.push_str("Actions=");
    let mut ids = BTreeSet::new();
    for action in actions {
        ensure!(
            valid_key(&action.id),
            "invalid desktop action ID: {:?}",
            action.id
        );
        ensure!(
            ids.insert(&action.id),
            "duplicate desktop action ID: {}",
            action.id
        );
        write!(out, "{};", action.id)?;
    }
    out.push('\n');
    for action in actions {
        writeln!(out, "\n[Desktop Action {}]", action.id)?;
        text(out, "Name", &action.name)?;
        for (locale, name) in &action.localized_names {
            check_locale(locale)?;
            text(out, &format!("Name[{locale}]"), name)?;
        }
        if let Some(icon) = &action.icon {
            text(out, "Icon", icon)?;
        }
        exec(out, app, &action.args).with_context(|| format!("desktop action {}", action.id))?;
    }
    Ok(())
}

fn mime_types(settings: &Settings) -> Result<Vec<String>> {
    let mut types = Vec::new();
    for mime in &settings.mime_types {
        let mime = mime.to_ascii_lowercase();
        ensure!(
            valid_mime_type(&mime)
                && mime
                    .strip_prefix("x-scheme-handler/")
                    .is_none_or(valid_scheme),
            "invalid desktop MIME type: {mime:?}"
        );
        if !types.contains(&mime) {
            types.push(mime);
        }
    }
    for scheme in &settings.url_schemes {
        ensure!(
            valid_scheme(scheme),
            "invalid desktop URL scheme: {scheme:?}"
        );
        let mime = format!("x-scheme-handler/{}", scheme.to_ascii_lowercase());
        if !types.contains(&mime) {
            types.push(mime);
        }
    }
    Ok(types)
}

fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn check_locale(locale: &str) -> Result<()> {
    ensure!(
        locale.starts_with(|c: char| c.is_ascii_alphabetic())
            && locale
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.@".contains(&b)),
        "invalid desktop locale: {locale:?}"
    );
    Ok(())
}

fn text(out: &mut String, key: &str, value: &str) -> Result<()> {
    ensure!(
        !value.trim().is_empty() && !value.contains(char::is_control),
        "invalid desktop {key} value"
    );
    writeln!(out, "{key}={}", value.replace('\\', "\\\\"))?;
    Ok(())
}

fn keywords(out: &mut String, key: &str, values: &[String]) -> Result<()> {
    // GIO drops the entire localized list when an item contains an escaped semicolon.
    ensure!(
        !values.iter().any(|value| value.contains(';')),
        "use separate array items for {key} instead of semicolons"
    );
    list(out, key, values)
}

fn list(out: &mut String, key: &str, values: &[String]) -> Result<()> {
    if values.is_empty() {
        return Ok(());
    }
    write!(out, "{key}=")?;
    for value in values {
        ensure!(
            !value.trim().is_empty() && !value.contains(char::is_control),
            "invalid desktop {key} item"
        );
        out.push_str(&value.replace('\\', "\\\\").replace(';', "\\;"));
        out.push(';');
    }
    out.push('\n');
    Ok(())
}

fn exec(out: &mut String, app: &App<'_>, args: &[String]) -> Result<()> {
    let mut command = format!("env SOLOR_APPLICATION_ID={} {}", app.id, app.binary);
    let mut has_input = false;
    for arg in args {
        command.push(' ');
        match arg.as_str() {
            "%f" | "%F" | "%u" | "%U" => {
                ensure!(
                    !has_input,
                    "desktop args accept only one of %f, %F, %u or %U"
                );
                has_input = true;
                command.push_str(arg);
            }
            "%i" | "%c" | "%k" => command.push_str(arg),
            _ => {
                let quoted = arg.is_empty()
                    || arg.contains([
                        ' ', '"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#',
                        '(', ')', '`',
                    ]);
                if quoted {
                    command.push('"');
                }
                for c in arg.chars() {
                    match c {
                        '"' | '\\' | '$' | '`' => command.push('\\'),
                        '%' => command.push('%'),
                        _ => {}
                    }
                    command.push(c);
                }
                if quoted {
                    command.push('"');
                }
            }
        }
    }
    // Desktop value escaping is applied after quoting each command argument.
    text(out, "Exec", &command)
}
