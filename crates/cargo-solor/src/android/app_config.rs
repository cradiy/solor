use super::{app_project::GradleProject, build::property, manifest::write_changed};
use anyhow::{Context, Result, ensure};
use cargo_metadata::Package;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const DEFAULT_ACTIVITY: &str = "dev.solor.android.SolorActivity";
const PNG_ICON: &str = "@mipmap/solor_app_icon";

pub(super) struct AppConfig {
    root: PathBuf,
    pub(super) application_id: Option<String>,
    pub(super) activity: Option<String>,
    pub(super) gradle: Option<GradleProject>,
    icon: Option<Icon>,
    permissions: BTreeMap<String, Option<i32>>,
    share_mime_types: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct FeatureManifest {
    receivers: BTreeSet<String>,
    permissions: BTreeSet<String>,
    services: BTreeMap<String, String>,
    providers: BTreeMap<String, String>,
}

enum Icon {
    Resource(String),
    Png(Vec<u8>),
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
            permissions: BTreeMap::new(),
            share_mime_types: BTreeSet::new(),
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
                    let icon = value
                        .as_str()
                        .context("Android icon must be a PNG path or resource reference")?;
                    app.icon = Some(if let Some(reference) = icon.strip_prefix('@') {
                        let (kind, name) = reference
                            .split_once('/')
                            .context("invalid Android icon resource reference")?;
                        let kind = kind.rsplit(':').next().unwrap_or(kind);
                        ensure!(
                            matches!(kind, "mipmap" | "drawable") && !name.is_empty(),
                            "Android icon must reference a mipmap or drawable resource"
                        );
                        Icon::Resource(icon.into())
                    } else {
                        let path = root.join(icon);
                        let bytes = fs::read(&path).with_context(|| {
                            format!("reading Android launcher icon {}", path.display())
                        })?;
                        ensure!(
                            bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
                            "Android launcher icon {} is not a PNG",
                            path.display()
                        );
                        Icon::Png(bytes)
                    });
                }
                "permissions" => {
                    let permissions = value
                        .as_array()
                        .context("Android permissions must be an array")?;
                    for permission in permissions {
                        let (name, max_sdk) = if let Some(name) = permission.as_str() {
                            (name, None)
                        } else {
                            let fields = permission
                                .as_object()
                                .context("Android permissions require a name or a table")?;
                            ensure!(
                                fields
                                    .keys()
                                    .all(|key| matches!(key.as_str(), "name" | "max-sdk")),
                                "Android permission tables accept name and max-sdk"
                            );
                            let name = fields
                                .get("name")
                                .and_then(|value| value.as_str())
                                .context("Android permission requires a name")?;
                            let max_sdk = fields.get("max-sdk").map(|value| {
                                value.as_i64().and_then(|level| i32::try_from(level).ok()).filter(|level| *level > 0)
                                    .context("Android permission max-sdk must be a positive API level")
                            }).transpose()?;
                            (name, max_sdk)
                        };
                        ensure!(
                            qualified_name(name),
                            "invalid Android permission name {name:?}"
                        );
                        let previous = app.permissions.insert(name.into(), max_sdk);
                        ensure!(
                            previous.is_none_or(|previous| previous == max_sdk),
                            "conflicting declarations for Android permission {name}"
                        );
                    }
                }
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
                    && app.permissions.is_empty()),
            "declare the application ID, icons and permissions in the app-owned Gradle project"
        );
        ensure!(
            app.gradle.is_none() || app.share_mime_types.is_empty(),
            "declare incoming share intent filters in the app-owned Gradle project's AndroidManifest.xml"
        );
        if app.gradle.is_none() && app.application_id.is_none() {
            app.application_id = crate::configured_application_id(package)?.map(str::to_owned);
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
        let icon = match &self.icon {
            Some(Icon::Png(bytes)) => {
                let resources = generated.join("res");
                let mipmap = resources.join("mipmap-nodpi");
                fs::create_dir_all(&mipmap)?;
                write_changed(&mipmap.join("solor_app_icon.png"), bytes)?;
                property(gradle, "solorIconResources", &resources);
                Some(PNG_ICON)
            }
            Some(Icon::Resource(resource)) => Some(resource.as_str()),
            None => None,
        };
        if icon.is_some()
            || !self.permissions.is_empty()
            || !self.share_mime_types.is_empty()
            || *features != FeatureManifest::default()
        {
            fs::create_dir_all(&generated)?;
            let overlay = generated.join("AndroidManifest.xml");
            write_changed(&overlay, self.manifest_overlay(icon, features)?.as_bytes())?;
            property(gradle, "solorAppManifest", &overlay);
        }
        Ok(())
    }

    fn manifest_overlay(&self, icon: Option<&str>, features: &FeatureManifest) -> Result<String> {
        let mut xml = String::from(
            "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n",
        );
        let mut permissions: BTreeMap<&str, Option<i32>> = features
            .permissions
            .iter()
            .map(|name| (name.as_str(), None))
            .collect();
        permissions.extend(
            self.permissions
                .iter()
                .map(|(name, api)| (name.as_str(), *api)),
        );
        for (name, max_sdk) in permissions {
            write!(xml, "    <uses-permission android:name=\"{name}\"")?;
            if let Some(max_sdk) = max_sdk {
                write!(xml, " android:maxSdkVersion=\"{max_sdk}\"")?;
            }
            xml.push_str(" />\n");
        }
        let components = !features.receivers.is_empty()
            || !features.services.is_empty()
            || !features.providers.is_empty()
            || !self.share_mime_types.is_empty();
        if icon.is_some() || components {
            xml.push_str("    <application");
            if let Some(icon) = icon {
                let icon = icon
                    .replace('&', "&amp;")
                    .replace('"', "&quot;")
                    .replace('<', "&lt;");
                write!(xml, " android:icon=\"{icon}\"")?;
            }
            if !components {
                xml.push_str(" />\n");
            } else {
                xml.push_str(">\n");
                if !self.share_mime_types.is_empty() {
                    xml.push_str(concat!(
                        "        <activity android:name=\"${solorActivity}\">\n",
                        "            <intent-filter>\n",
                        "                <action android:name=\"android.intent.action.SEND\" />\n",
                        "                <action android:name=\"android.intent.action.SEND_MULTIPLE\" />\n",
                        "                <category android:name=\"android.intent.category.DEFAULT\" />\n",
                    ));
                    for mime in &self.share_mime_types {
                        let mime = mime.replace('&', "&amp;");
                        writeln!(xml, "                <data android:mimeType=\"{mime}\" />")?;
                    }
                    xml.push_str("            </intent-filter>\n        </activity>\n");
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
        for (key, entries) in [
            ("feature-receivers", &mut manifest.receivers),
            ("feature-permissions", &mut manifest.permissions),
        ] {
            if let Some(table) = config.get(key) {
                let table = table
                    .as_object()
                    .with_context(|| format!("Android {key} must be a table"))?;
                for names in features.iter().filter_map(|feature| table.get(feature)) {
                    for name in names
                        .as_array()
                        .with_context(|| format!("Android {key} entries must be arrays"))?
                    {
                        let name = name
                            .as_str()
                            .filter(|name| qualified_name(name))
                            .with_context(|| {
                                format!("Android {key} requires fully qualified names")
                            })?;
                        entries.insert(name.to_owned());
                    }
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
