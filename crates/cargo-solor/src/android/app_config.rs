use super::{app_project::GradleProject, build::property, manifest::write_changed};
use anyhow::{Context, Result, ensure};
use cargo_metadata::Package;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const DEFAULT_ACTIVITY: &str = "dev.solor.android.SolorActivity";
const DEFAULT_ICON_RESOURCE: &str = "solor_app_icon";
const APP_ICON_META_KEY: &str = "dev.solor.android.APP_ICON";

pub(super) struct AppConfig {
    root: PathBuf,
    pub(super) application_id: Option<String>,
    pub(super) activity: Option<String>,
    pub(super) gradle: Option<GradleProject>,
    icon: Option<Icon>,
    alternate_icons: BTreeMap<String, Icon>,
    permissions: BTreeMap<String, Permission>,
    share_mime_types: BTreeSet<String>,
    deep_links: Vec<DeepLink>,
}

struct DeepLink {
    schemes: BTreeSet<String>,
    host: Option<String>,
    port: Option<u16>,
    path: Option<(&'static str, String)>,
    auto_verify: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct FeatureManifest {
    receivers: BTreeSet<String>,
    permissions: BTreeMap<String, Permission>,
    services: BTreeMap<String, String>,
    providers: BTreeMap<String, String>,
    hardware: BTreeMap<String, bool>,
}

enum Icon {
    Resource(String),
    Png(Vec<u8>),
    Adaptive(AdaptiveIcon),
}

struct AdaptiveIcon {
    foreground: DrawableLayer,
    background: BackgroundLayer,
    monochrome: Option<DrawableLayer>,
    legacy: Option<Vec<u8>>,
}

enum DrawableLayer {
    Resource(String),
    Png(Vec<u8>),
    Xml(Vec<u8>),
}

enum BackgroundLayer {
    Color(String),
    Drawable(DrawableLayer),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Permission {
    max_sdk: Option<i32>,
    never_for_location: bool,
}

fn read_permissions(value: &Value, permissions: &mut BTreeMap<String, Permission>) -> Result<()> {
    for value in value
        .as_array()
        .context("Android permissions must be an array")?
    {
        let (name, permission) = if let Some(name) = value.as_str() {
            (name, Permission::default())
        } else {
            let fields = value
                .as_object()
                .context("Android permissions require a name or a table")?;
            ensure!(
                fields
                    .keys()
                    .all(|key| matches!(key.as_str(), "name" | "max-sdk" | "never-for-location")),
                "Android permission tables accept name, max-sdk and never-for-location"
            );
            let name = fields
                .get("name")
                .and_then(Value::as_str)
                .context("Android permission requires a name")?;
            let max_sdk = fields
                .get("max-sdk")
                .map(|value| {
                    value
                        .as_i64()
                        .and_then(|level| i32::try_from(level).ok())
                        .filter(|level| *level > 0)
                        .context("Android permission max-sdk must be a positive API level")
                })
                .transpose()?;
            let never_for_location = fields
                .get("never-for-location")
                .map(|value| {
                    value
                        .as_bool()
                        .context("Android permission never-for-location must be a boolean")
                })
                .transpose()?
                .unwrap_or_default();
            (
                name,
                Permission {
                    max_sdk,
                    never_for_location,
                },
            )
        };
        ensure!(
            qualified_name(name),
            "invalid Android permission name {name:?}"
        );
        let previous = permissions.insert(name.into(), permission);
        ensure!(
            previous.is_none_or(|previous| previous == permission),
            "conflicting declarations for Android permission {name}"
        );
    }
    Ok(())
}

impl AppConfig {
    pub(super) fn read(package: &Package) -> Result<Self> {
        let root = package
            .manifest_path
            .as_std_path()
            .parent()
            .context("Android package has no source directory")?;
        let mut app = Self {
            root: root.into(),
            application_id: None,
            activity: None,
            gradle: None,
            icon: None,
            alternate_icons: BTreeMap::new(),
            permissions: BTreeMap::new(),
            share_mime_types: BTreeSet::new(),
            deep_links: Vec::new(),
        };
        let fields = package
            .metadata
            .pointer("/solor/android")
            .map(|config| {
                config
                    .as_object()
                    .context("package.metadata.solor.android must be a table")
            })
            .transpose()?;
        for (key, value) in fields.into_iter().flatten() {
            match key.as_str() {
                "application-id" => {
                    let id = value
                        .as_str()
                        .context("Android application-id must be a string")?;
                    validate_application_id(id)?;
                    app.application_id = Some(id.into());
                }
                "activity" => {
                    let activity = value
                        .as_str()
                        .context("Android activity must be a class name")?;
                    ensure!(
                        qualified_name(activity),
                        "Android activity must be a fully qualified class name"
                    );
                    app.activity = Some(activity.into());
                }
                "icon" => {
                    app.icon = Some(read_icon(root, value, "icon")?);
                }
                "alternate-icons" => {
                    let entries = value
                        .as_object()
                        .context("Android alternate-icons must be a table")?;
                    for (name, icon) in entries {
                        ensure!(
                            valid_alternate_icon_name(name),
                            "invalid Android alternate icon name {name:?}; use lowercase ASCII letters, digits, and underscores starting with a letter, and avoid \"default\""
                        );
                        let parsed = read_icon(root, icon, &format!("alternate icon {name:?}"))?;
                        app.alternate_icons.insert(name.clone(), parsed);
                    }
                }
                "permissions" => read_permissions(value, &mut app.permissions)?,
                "share-mime-types" => {
                    let types = value
                        .as_array()
                        .context("Android share-mime-types must be an array")?;
                    for mime in types {
                        let mime = mime
                            .as_str()
                            .context("Android share-mime-types requires MIME type strings")?;
                        ensure!(
                            share_mime_type(mime),
                            "invalid Android share MIME type {mime:?}"
                        );
                        app.share_mime_types.insert(mime.to_ascii_lowercase());
                    }
                }
                "deep-links" => {
                    let links = value
                        .as_array()
                        .context("Android deep-links must be an array")?;
                    for link in links {
                        let fields = link
                            .as_object()
                            .context("Android deep-links entries must be tables")?;
                        let mut link = DeepLink {
                            schemes: BTreeSet::new(),
                            host: None,
                            port: None,
                            path: None,
                            auto_verify: false,
                        };
                        for (key, value) in fields {
                            match key.as_str() {
                                "schemes" => {
                                    let schemes = value
                                        .as_array()
                                        .context("Android deep link schemes must be an array")?;
                                    for scheme in schemes {
                                        let scheme = scheme.as_str().filter(|scheme| valid_scheme(scheme))
                                            .context("Android deep link schemes require valid URI scheme strings")?;
                                        link.schemes.insert(scheme.to_ascii_lowercase());
                                    }
                                }
                                "host" => {
                                    let host = value.as_str().filter(|host| valid_link_host(host))
                                        .context("Android deep link host must be a hostname, IP address, or wildcard host")?;
                                    link.host = Some(host.to_ascii_lowercase());
                                }
                                "port" => {
                                    link.port = Some(value.as_u64().and_then(|port| u16::try_from(port).ok())
                                        .context("Android deep link port must be an integer from 0 to 65535")?);
                                }
                                "path" | "path-prefix" => {
                                    ensure!(
                                        link.path.is_none(),
                                        "declare either path or path-prefix per Android deep link"
                                    );
                                    let path = value.as_str()
                                        .filter(|path| path.starts_with('/') && !path.chars().any(char::is_control))
                                        .context("Android deep link paths must start with / and contain no control characters")?;
                                    let attribute =
                                        if key == "path" { "path" } else { "pathPrefix" };
                                    link.path = Some((attribute, path.into()));
                                }
                                "auto-verify" => {
                                    link.auto_verify = value.as_bool().context(
                                        "Android deep link auto-verify must be a boolean",
                                    )?;
                                }
                                _ => anyhow::bail!("unknown Android deep link setting {key:?}"),
                            }
                        }
                        link.validate()?;
                        app.deep_links.push(link);
                    }
                }
                "gradle" => {
                    let fields = value
                        .as_object()
                        .context("Android gradle must be a table")?;
                    let mut gradle = GradleProject::new(root);
                    for (key, value) in fields {
                        if key == "min-sdk" {
                            let api = value
                                .as_u64()
                                .and_then(|api| u32::try_from(api).ok())
                                .filter(|api| *api > 0)
                                .context("Android Gradle min-sdk must be a positive API level")?;
                            gradle.min_sdk = Some(api);
                            continue;
                        }
                        let value = value
                            .as_str()
                            .with_context(|| format!("Android Gradle {key} must be a string"))?;
                        ensure!(
                            !value.trim().is_empty(),
                            "Android Gradle {key} cannot be empty"
                        );
                        match key.as_str() {
                            "project" => gradle.project = root.join(value),
                            "debug-apk" => gradle.debug_apk = Some(value.into()),
                            "release-apk" => gradle.release_apk = Some(value.into()),
                            "release-aab" => gradle.release_aab = Some(value.into()),
                            _ => anyhow::bail!("unknown Solor Android Gradle setting {key:?}"),
                        }
                    }
                    app.gradle = Some(gradle);
                }
                _ => anyhow::bail!("unknown Solor Android setting {key:?}"),
            }
        }
        ensure!(
            app.gradle.is_none()
                || (app.application_id.is_none()
                    && app.icon.is_none()
                    && app.alternate_icons.is_empty()
                    && app.permissions.is_empty()),
            "declare the application ID, icons and permissions in the app-owned Gradle project"
        );
        ensure!(
            app.gradle.is_none() || (app.share_mime_types.is_empty() && app.deep_links.is_empty()),
            "declare share and deep link intent filters in the app-owned Gradle project's AndroidManifest.xml"
        );
        if app.gradle.is_none() && app.application_id.is_none() {
            app.application_id = crate::configured_application_id(package, &[])?.map(str::to_owned);
        }
        Ok(app)
    }

    pub(super) fn activity(&self) -> &str {
        self.activity.as_deref().unwrap_or(DEFAULT_ACTIVITY)
    }

    pub(super) fn validate_features(&self, features: &BTreeSet<String>) -> Result<()> {
        ensure!(
            self.share_mime_types.is_empty() || features.contains("sharing"),
            "Android share-mime-types requires the sharing Cargo feature on solor-platform or solor-android"
        );
        Ok(())
    }

    pub(super) fn validate_min_sdk(&self, min_sdk: u32) -> Result<()> {
        if min_sdk >= 26 {
            return Ok(());
        }
        let needs_legacy = self
            .icon
            .iter()
            .chain(self.alternate_icons.values())
            .any(|icon| matches!(icon, Icon::Adaptive(adaptive) if adaptive.legacy.is_none()));
        ensure!(
            !needs_legacy,
            "Android adaptive icons require min-sdk >= 26 or a legacy PNG fallback"
        );
        Ok(())
    }

    pub(super) fn configure(
        &self,
        project: &Path,
        features: &FeatureManifest,
        gradle: &mut Command,
    ) -> Result<()> {
        gradle.arg(format!("-PsolorActivity={}", self.activity()));
        for (directory, key) in [
            ("android/kotlin", "solorAppKotlin"),
            ("android/res", "solorAppResources"),
        ] {
            let path = self.root.join(directory);
            if path.is_dir() {
                property(gradle, key, &path);
            }
        }
        let generated = project.join("solor-app");
        let resources = generated.join("res");
        let mut resource_files = BTreeMap::new();
        let mut colors = BTreeMap::new();
        let icon = self.icon.as_ref().map(|icon| {
            stage_icon(
                DEFAULT_ICON_RESOURCE,
                icon,
                &mut resource_files,
                &mut colors,
            )
        });
        let alternate_icons: BTreeMap<String, String> = self
            .alternate_icons
            .iter()
            .map(|(name, icon)| {
                let res_name = format!("{DEFAULT_ICON_RESOURCE}_{name}");
                let reference = stage_icon(&res_name, icon, &mut resource_files, &mut colors);
                (name.clone(), reference)
            })
            .collect();
        if !colors.is_empty() {
            resource_files.insert(
                PathBuf::from("values/solor_app_icons.xml"),
                render_color_values(&colors).into_bytes(),
            );
        }
        if !resource_files.is_empty() {
            sync_generated_directory(&resources, &resource_files)?;
            property(gradle, "solorIconResources", &resources);
        } else if resources.exists() {
            fs::remove_dir_all(&resources)?;
        }
        if !alternate_icons.is_empty() {
            gradle.arg("-PsolorAlternateIcons=true");
        }
        if icon.is_some()
            || !alternate_icons.is_empty()
            || !self.permissions.is_empty()
            || !self.share_mime_types.is_empty()
            || !self.deep_links.is_empty()
            || *features != FeatureManifest::default()
        {
            fs::create_dir_all(&generated)?;
            let overlay = generated.join("AndroidManifest.xml");
            write_changed(
                &overlay,
                self.manifest_overlay(icon.as_deref(), &alternate_icons, features)?
                    .as_bytes(),
            )?;
            property(gradle, "solorAppManifest", &overlay);
        }
        Ok(())
    }

    fn manifest_overlay(
        &self,
        icon: Option<&str>,
        alternate_icons: &BTreeMap<String, String>,
        features: &FeatureManifest,
    ) -> Result<String> {
        let mut xml = String::from(
            "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n",
        );
        let mut permissions: BTreeMap<_, _> = features
            .permissions
            .iter()
            .map(|(name, permission)| (name.as_str(), *permission))
            .collect();
        permissions.extend(
            self.permissions
                .iter()
                .map(|(name, api)| (name.as_str(), *api)),
        );
        for (name, permission) in permissions {
            write!(xml, "    <uses-permission android:name=\"{name}\"")?;
            if let Some(max_sdk) = permission.max_sdk {
                write!(xml, " android:maxSdkVersion=\"{max_sdk}\"")?;
            }
            if permission.never_for_location {
                xml.push_str(" android:usesPermissionFlags=\"neverForLocation\"");
            }
            xml.push_str(" />\n");
        }
        for (name, required) in &features.hardware {
            writeln!(
                xml,
                "    <uses-feature android:name=\"{name}\" android:required=\"{required}\" />"
            )?;
        }
        let activity_filters = !self.share_mime_types.is_empty() || !self.deep_links.is_empty();
        let has_alternates = !alternate_icons.is_empty();
        let components = !features.receivers.is_empty()
            || !features.services.is_empty()
            || !features.providers.is_empty()
            || activity_filters
            || has_alternates;
        if icon.is_some() || components {
            xml.push_str("    <application");
            if let Some(icon) = icon {
                let icon = xml_attribute(icon);
                write!(xml, " android:icon=\"{icon}\"")?;
            }
            if !components {
                xml.push_str(" />\n");
            } else {
                xml.push_str(">\n");
                if activity_filters {
                    xml.push_str("        <activity android:name=\"${solorActivity}\">\n");
                    self.write_intent_filters(&mut xml)?;
                    xml.push_str("        </activity>\n");
                }
                if has_alternates {
                    write_launcher_alias(
                        &mut xml,
                        "${applicationId}.SolorIconDefault",
                        true,
                        icon,
                        "default",
                    )?;
                    for (name, alias_icon) in alternate_icons {
                        let alias_name = format!("${{applicationId}}.SolorIcon_{name}");
                        let meta_value = format!("icon:{name}");
                        write_launcher_alias(
                            &mut xml,
                            &alias_name,
                            false,
                            Some(alias_icon.as_str()),
                            &meta_value,
                        )?;
                    }
                }
                for name in &features.receivers {
                    writeln!(
                        xml,
                        "        <receiver android:name=\"{name}\" android:exported=\"false\" />"
                    )?;
                }
                for (name, service_type) in &features.services {
                    writeln!(
                        xml,
                        "        <service android:name=\"{name}\" android:exported=\"false\" android:foregroundServiceType=\"{service_type}\" />"
                    )?;
                }
                for (name, authority) in &features.providers {
                    writeln!(
                        xml,
                        "        <provider android:name=\"{name}\" android:authorities=\"${{applicationId}}.{authority}\" android:exported=\"false\" android:grantUriPermissions=\"true\" />"
                    )?;
                }
                xml.push_str("    </application>\n");
            }
        }
        xml.push_str("</manifest>\n");
        Ok(xml)
    }

    fn write_intent_filters(&self, xml: &mut String) -> std::fmt::Result {
        if !self.share_mime_types.is_empty() {
            xml.push_str(concat!(
                "            <intent-filter>\n",
                "                <action android:name=\"android.intent.action.SEND\" />\n",
                "                <action android:name=\"android.intent.action.SEND_MULTIPLE\" />\n",
                "                <category android:name=\"android.intent.category.DEFAULT\" />\n",
            ));
            for mime in &self.share_mime_types {
                let mime = xml_attribute(mime);
                writeln!(xml, "                <data android:mimeType=\"{mime}\" />")?;
            }
            xml.push_str("            </intent-filter>\n");
        }
        for link in &self.deep_links {
            link.write_filter(xml)?;
        }
        Ok(())
    }
}

impl DeepLink {
    fn validate(&self) -> Result<()> {
        ensure!(
            !self.schemes.is_empty(),
            "Android deep links require at least one scheme"
        );
        ensure!(
            self.host.is_some()
                || (self.path.is_none()
                    && self.port.is_none()
                    && !self.schemes.contains("http")
                    && !self.schemes.contains("https")),
            "Android HTTP and HTTPS deep links and links with a path or port require a host"
        );
        if self.auto_verify {
            ensure!(
                self.schemes.len() == 2
                    && self.schemes.contains("http")
                    && self.schemes.contains("https"),
                "Android App Links require the http and https schemes with auto-verify"
            );
        }
        Ok(())
    }

    fn write_filter(&self, xml: &mut String) -> std::fmt::Result {
        xml.push_str("            <intent-filter");
        if self.auto_verify {
            xml.push_str(" android:autoVerify=\"true\"");
        }
        xml.push_str(concat!(
            ">\n",
            "                <action android:name=\"android.intent.action.VIEW\" />\n",
            "                <category android:name=\"android.intent.category.DEFAULT\" />\n",
            "                <category android:name=\"android.intent.category.BROWSABLE\" />\n",
        ));
        for scheme in &self.schemes {
            writeln!(xml, "                <data android:scheme=\"{scheme}\" />")?;
        }
        if let Some(host) = &self.host {
            write!(xml, "                <data android:host=\"{host}\"")?;
            if let Some(port) = self.port {
                write!(xml, " android:port=\"{port}\"")?;
            }
            if let Some((attribute, path)) = &self.path {
                let path = xml_attribute(path);
                write!(xml, " android:{attribute}=\"{path}\"")?;
            }
            xml.push_str(" />\n");
        }
        xml.push_str("            </intent-filter>\n");
        Ok(())
    }
}

fn xml_attribute(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
}

fn valid_scheme(scheme: &str) -> bool {
    scheme.starts_with(|ch: char| ch.is_ascii_alphabetic())
        && scheme
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || b"+.-".contains(&ch))
}

fn valid_link_host(host: &str) -> bool {
    if let Some(ipv6) = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
    {
        return ipv6.parse::<std::net::Ipv6Addr>().is_ok();
    }
    !host.is_empty()
        && host
            .strip_prefix('*')
            .unwrap_or(host)
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || b"-._".contains(&ch))
}

fn share_mime_type(mime: &str) -> bool {
    let token = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || b"!#$%&'+-.^_`|~".contains(&ch))
    };
    mime == "*/*"
        || mime
            .split_once('/')
            .is_some_and(|(kind, subtype)| token(kind) && (subtype == "*" || token(subtype)))
}

impl FeatureManifest {
    pub(super) fn read(host: &Package, features: &BTreeSet<String>) -> Result<Self> {
        let mut manifest = Self::default();
        let Some(config) = host.metadata.pointer("/solor/android") else {
            return Ok(manifest);
        };
        if let Some(table) = config.get("feature-receivers") {
            let table = table
                .as_object()
                .context("Android feature-receivers must be a table")?;
            for names in features.iter().filter_map(|feature| table.get(feature)) {
                for name in names
                    .as_array()
                    .context("Android feature-receivers entries must be arrays")?
                {
                    let name = name
                        .as_str()
                        .filter(|name| qualified_name(name))
                        .context("Android feature-receivers requires fully qualified names")?;
                    manifest.receivers.insert(name.to_owned());
                }
            }
        }
        if let Some(table) = config.get("feature-permissions") {
            let table = table
                .as_object()
                .context("Android feature-permissions must be a table")?;
            for permissions in features.iter().filter_map(|feature| table.get(feature)) {
                read_permissions(permissions, &mut manifest.permissions)?;
            }
        }
        if let Some(table) = config.get("feature-hardware") {
            let table = table
                .as_object()
                .context("Android feature-hardware must be a table")?;
            for hardware in features.iter().filter_map(|feature| table.get(feature)) {
                for (name, required) in hardware
                    .as_object()
                    .context("Android hardware declarations must be tables")?
                {
                    ensure!(
                        qualified_name(name),
                        "invalid Android hardware feature name {name:?}"
                    );
                    let required = required
                        .as_bool()
                        .context("Android hardware feature requirements must be booleans")?;
                    let previous = manifest.hardware.insert(name.clone(), required);
                    ensure!(
                        previous.is_none_or(|previous| previous == required),
                        "conflicting declarations for Android hardware feature {name}"
                    );
                }
            }
        }
        if let Some(table) = config.get("feature-services") {
            let table = table
                .as_object()
                .context("Android feature-services must be a table")?;
            for services in features.iter().filter_map(|feature| table.get(feature)) {
                for (name, service_type) in services
                    .as_object()
                    .context("Android feature service declarations must be tables")?
                {
                    ensure!(
                        qualified_name(name),
                        "invalid Android feature service name {name:?}"
                    );
                    let service_type = service_type
                        .as_str()
                        .filter(|types| {
                            types.split('|').all(|kind| {
                                !kind.is_empty()
                                    && kind.bytes().all(|ch| ch.is_ascii_alphanumeric())
                            })
                        })
                        .context("invalid Android foreground service type")?;
                    let previous = manifest.services.insert(name.clone(), service_type.into());
                    ensure!(
                        previous.is_none_or(|previous| previous == service_type),
                        "conflicting declarations for Android service {name}"
                    );
                }
            }
        }
        if let Some(table) = config.get("feature-providers") {
            let table = table
                .as_object()
                .context("Android feature-providers must be a table")?;
            for providers in features.iter().filter_map(|feature| table.get(feature)) {
                for (name, authority) in providers
                    .as_object()
                    .context("Android feature provider declarations must be tables")?
                {
                    ensure!(
                        qualified_name(name),
                        "invalid Android provider name {name:?}"
                    );
                    let authority = authority
                        .as_str()
                        .filter(|suffix| qualified_name(suffix))
                        .context("invalid Android provider authority suffix")?;
                    ensure!(
                        !manifest
                            .providers
                            .iter()
                            .any(|(class, suffix)| class != name && suffix == authority),
                        "duplicate Android provider authority suffix {authority}"
                    );
                    let previous = manifest.providers.insert(name.clone(), authority.into());
                    ensure!(
                        previous.is_none_or(|previous| previous == authority),
                        "conflicting declarations for Android provider {name}"
                    );
                }
            }
        }
        Ok(manifest)
    }
}

fn read_icon(root: &Path, value: &Value, label: &str) -> Result<Icon> {
    if let Some(icon) = value.as_str() {
        if icon.starts_with('@') {
            validate_resource_ref(icon, &["mipmap", "drawable"], label)?;
            return Ok(Icon::Resource(icon.into()));
        }
        return Ok(Icon::Png(read_png(root, icon, label)?));
    }
    let fields = value.as_object().with_context(|| {
        format!("Android {label} must be a PNG path, resource reference, or adaptive icon table")
    })?;
    for key in fields.keys() {
        ensure!(
            matches!(
                key.as_str(),
                "foreground" | "background" | "monochrome" | "legacy"
            ),
            "unknown Android adaptive {label} setting {key:?}"
        );
    }
    let foreground = fields
        .get("foreground")
        .and_then(Value::as_str)
        .with_context(|| format!("Android adaptive {label} requires a foreground string"))?;
    let background = fields
        .get("background")
        .and_then(Value::as_str)
        .with_context(|| format!("Android adaptive {label} requires a background string"))?;
    let monochrome = fields
        .get("monochrome")
        .map(|value| {
            let value = value
                .as_str()
                .with_context(|| format!("Android adaptive {label} monochrome must be a string"))?;
            read_drawable_layer(root, value, &format!("{label} monochrome"))
        })
        .transpose()?;
    let legacy = fields
        .get("legacy")
        .map(|value| {
            let value = value
                .as_str()
                .with_context(|| format!("Android adaptive {label} legacy must be a PNG path"))?;
            read_png(root, value, &format!("{label} legacy"))
        })
        .transpose()?;
    Ok(Icon::Adaptive(AdaptiveIcon {
        foreground: read_drawable_layer(root, foreground, &format!("{label} foreground"))?,
        background: read_background_layer(root, background, &format!("{label} background"))?,
        monochrome,
        legacy,
    }))
}

fn read_drawable_layer(root: &Path, value: &str, label: &str) -> Result<DrawableLayer> {
    if value.starts_with('@') {
        validate_resource_ref(value, &["drawable", "mipmap"], label)?;
        return Ok(DrawableLayer::Resource(value.into()));
    }
    let path = root.join(value);
    let bytes =
        fs::read(&path).with_context(|| format!("reading Android {label} {}", path.display()))?;
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok(DrawableLayer::Png(bytes));
    }
    let is_xml = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("xml"));
    if is_xml {
        let text = std::str::from_utf8(&bytes)
            .with_context(|| format!("Android {label} {} is not valid UTF-8", path.display()))?;
        let trimmed = text.trim_start_matches('\u{feff}').trim();
        ensure!(
            trimmed.starts_with('<') && trimmed.ends_with('>'),
            "Android {label} {} is not a valid XML drawable",
            path.display()
        );
        return Ok(DrawableLayer::Xml(bytes));
    }
    anyhow::bail!(
        "Android {label} {} must be a PNG or XML drawable",
        path.display()
    )
}

fn read_background_layer(root: &Path, value: &str, label: &str) -> Result<BackgroundLayer> {
    if value.starts_with('#') {
        ensure!(
            valid_android_color(value),
            "Android {label} color {value:?} must use #RGB, #ARGB, #RRGGBB, or #AARRGGBB"
        );
        return Ok(BackgroundLayer::Color(value.into()));
    }
    if value.starts_with('@') {
        validate_resource_ref(value, &["color", "drawable", "mipmap"], label)?;
        return Ok(BackgroundLayer::Drawable(DrawableLayer::Resource(
            value.into(),
        )));
    }
    Ok(BackgroundLayer::Drawable(read_drawable_layer(
        root, value, label,
    )?))
}

fn read_png(root: &Path, relative: &str, label: &str) -> Result<Vec<u8>> {
    let path = root.join(relative);
    let bytes = fs::read(&path)
        .with_context(|| format!("reading Android launcher {label} {}", path.display()))?;
    ensure!(
        bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "Android launcher {label} {} is not a PNG",
        path.display()
    );
    Ok(bytes)
}

fn validate_resource_ref(value: &str, allowed_kinds: &[&str], label: &str) -> Result<()> {
    let reference = value
        .strip_prefix('@')
        .with_context(|| format!("invalid Android {label} resource reference"))?;
    let (kind, name) = reference
        .split_once('/')
        .with_context(|| format!("invalid Android {label} resource reference"))?;
    let kind = kind.rsplit(':').next().unwrap_or(kind);
    ensure!(
        allowed_kinds.contains(&kind) && !name.is_empty(),
        "Android {label} must reference a {} resource",
        allowed_kinds.join(" or ")
    );
    Ok(())
}

fn valid_android_color(value: &str) -> bool {
    value.strip_prefix('#').is_some_and(|hex| {
        matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

fn valid_alternate_icon_name(name: &str) -> bool {
    name != "default"
        && name.starts_with(|ch: char| ch.is_ascii_lowercase())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn stage_icon(
    res_name: &str,
    icon: &Icon,
    files: &mut BTreeMap<PathBuf, Vec<u8>>,
    colors: &mut BTreeMap<String, String>,
) -> String {
    match icon {
        Icon::Resource(reference) => reference.clone(),
        Icon::Png(bytes) => {
            files.insert(
                PathBuf::from(format!("mipmap-nodpi/{res_name}.png")),
                bytes.clone(),
            );
            format!("@mipmap/{res_name}")
        }
        Icon::Adaptive(adaptive) => {
            let background = match &adaptive.background {
                BackgroundLayer::Color(hex) => {
                    let color_name = format!("{res_name}_background");
                    colors.insert(color_name.clone(), hex.clone());
                    format!("@color/{color_name}")
                }
                BackgroundLayer::Drawable(layer) => {
                    stage_drawable_layer(&format!("{res_name}_background"), layer, files)
                }
            };
            let foreground = stage_drawable_layer(
                &format!("{res_name}_foreground"),
                &adaptive.foreground,
                files,
            );
            let monochrome = adaptive
                .monochrome
                .as_ref()
                .map(|layer| stage_drawable_layer(&format!("{res_name}_monochrome"), layer, files));
            if let Some(legacy) = &adaptive.legacy {
                files.insert(
                    PathBuf::from(format!("mipmap-nodpi/{res_name}.png")),
                    legacy.clone(),
                );
            }
            let mut xml = String::from(concat!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n",
                "<adaptive-icon xmlns:android=\"http://schemas.android.com/apk/res/android\">\n",
            ));
            let background = xml_attribute(&background);
            let foreground = xml_attribute(&foreground);
            let _ = writeln!(xml, "    <background android:drawable=\"{background}\" />");
            let _ = writeln!(xml, "    <foreground android:drawable=\"{foreground}\" />");
            if let Some(monochrome) = monochrome {
                let monochrome = xml_attribute(&monochrome);
                let _ = writeln!(xml, "    <monochrome android:drawable=\"{monochrome}\" />");
            }
            xml.push_str("</adaptive-icon>\n");
            files.insert(
                PathBuf::from(format!("mipmap-anydpi-v26/{res_name}.xml")),
                xml.into_bytes(),
            );
            format!("@mipmap/{res_name}")
        }
    }
}

fn stage_drawable_layer(
    res_name: &str,
    layer: &DrawableLayer,
    files: &mut BTreeMap<PathBuf, Vec<u8>>,
) -> String {
    match layer {
        DrawableLayer::Resource(reference) => reference.clone(),
        DrawableLayer::Png(bytes) => {
            files.insert(
                PathBuf::from(format!("drawable-nodpi/{res_name}.png")),
                bytes.clone(),
            );
            format!("@drawable/{res_name}")
        }
        DrawableLayer::Xml(bytes) => {
            files.insert(
                PathBuf::from(format!("drawable/{res_name}.xml")),
                bytes.clone(),
            );
            format!("@drawable/{res_name}")
        }
    }
}

fn render_color_values(colors: &BTreeMap<String, String>) -> String {
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<resources>\n");
    for (name, value) in colors {
        let _ = writeln!(xml, "    <color name=\"{name}\">{value}</color>");
    }
    xml.push_str("</resources>\n");
    xml
}

fn sync_generated_directory(root: &Path, expected: &BTreeMap<PathBuf, Vec<u8>>) -> Result<()> {
    fs::create_dir_all(root)?;
    prune_stale_files(root, root, expected)?;
    for (relative, contents) in expected {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        write_changed(&path, contents)?;
    }
    Ok(())
}

fn prune_stale_files(root: &Path, dir: &Path, expected: &BTreeMap<PathBuf, Vec<u8>>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            prune_stale_files(root, &path, expected)?;
            if fs::read_dir(&path)?.next().is_none() {
                fs::remove_dir(&path)?;
            }
        } else if let Ok(relative) = path.strip_prefix(root)
            && !expected.contains_key(relative)
        {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

fn write_launcher_alias(
    xml: &mut String,
    name: &str,
    enabled: bool,
    icon: Option<&str>,
    meta_value: &str,
) -> std::fmt::Result {
    write!(
        xml,
        "        <activity-alias android:name=\"{name}\" android:targetActivity=\"${{solorActivity}}\" android:exported=\"true\" android:enabled=\"{enabled}\""
    )?;
    if let Some(icon) = icon {
        let icon = xml_attribute(icon);
        write!(xml, " android:icon=\"{icon}\"")?;
    }
    xml.push_str(">\n");
    xml.push_str(concat!(
        "            <intent-filter>\n",
        "                <action android:name=\"android.intent.action.MAIN\" />\n",
        "                <category android:name=\"android.intent.category.LAUNCHER\" />\n",
        "            </intent-filter>\n",
    ));
    let meta_value = xml_attribute(meta_value);
    writeln!(
        xml,
        "            <meta-data android:name=\"{APP_ICON_META_KEY}\" android:value=\"{meta_value}\" />"
    )?;
    xml.push_str("        </activity-alias>\n");
    Ok(())
}

pub(super) fn validate_application_id(id: &str) -> Result<()> {
    ensure!(
        id.contains('.')
            && id.split('.').all(|segment| {
                segment.starts_with(|ch: char| ch.is_ascii_alphabetic())
                    && segment
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
            }),
        "Android application ID must contain at least two dot-separated identifiers starting with ASCII letters"
    );
    Ok(())
}

fn qualified_name(value: &str) -> bool {
    value.contains('.')
        && value.split('.').all(|part| {
            let mut characters = part.chars();
            characters
                .next()
                .is_some_and(|ch| ch.is_alphabetic() || matches!(ch, '_' | '$'))
                && characters.all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '$'))
        })
}

#[cfg(test)]
#[path = "../../tests/unit/android_app_config.rs"]
mod tests;
