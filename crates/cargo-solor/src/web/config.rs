use anyhow::{Context, Result, bail, ensure};
use cargo_metadata::Package;
use std::{fmt::Write as _, fs, path::Path};

const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";
const ICO_MAGIC: &[u8] = &[0x00, 0x00, 0x01, 0x00];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WebIconFormat {
    Svg,
    Png,
    Ico,
}

impl WebIconFormat {
    pub(super) fn file_name(self) -> &'static str {
        match self {
            Self::Svg => "favicon.svg",
            Self::Png => "favicon.png",
            Self::Ico => "favicon.ico",
        }
    }

    pub(super) fn mime_type(self) -> &'static str {
        match self {
            Self::Svg => "image/svg+xml",
            Self::Png => "image/png",
            Self::Ico => "image/x-icon",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WebIcon {
    pub(super) format: WebIconFormat,
    pub(super) bytes: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct WebConfig {
    pub(super) icon: Option<WebIcon>,
    pub(super) apple_touch_icon: Option<Vec<u8>>,
}

impl WebConfig {
    pub(super) fn read(package: &Package) -> Result<Self> {
        let root = package
            .manifest_path
            .as_std_path()
            .parent()
            .context("Web package has no source directory")?;
        Self::read_from_metadata(root, &package.metadata)
    }

    pub(super) fn read_from_metadata(root: &Path, metadata: &serde_json::Value) -> Result<Self> {
        let mut config = Self::default();
        let fields = metadata
            .pointer("/solor/web")
            .map(|value| {
                value
                    .as_object()
                    .context("package.metadata.solor.web must be a table")
            })
            .transpose()?;
        for (key, value) in fields.into_iter().flatten() {
            match key.as_str() {
                "icon" => {
                    let relative = value
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                        .context("Web icon must be a non-empty file path")?;
                    config.icon = Some(read_web_icon(root, relative)?);
                }
                "apple-touch-icon" => {
                    let relative = value
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                        .context("Web apple-touch-icon must be a non-empty PNG file path")?;
                    config.apple_touch_icon =
                        Some(read_png(root, relative, "Web apple-touch-icon")?);
                }
                _ => bail!("unsupported key {key:?} under [package.metadata.solor.web]"),
            }
        }
        Ok(config)
    }

    pub(super) fn write_assets(&self, output: &Path) -> Result<()> {
        if let Some(icon) = &self.icon {
            let dest = output.join(icon.format.file_name());
            fs::write(&dest, &icon.bytes)
                .with_context(|| format!("writing Web icon {}", dest.display()))?;
        }
        if let Some(bytes) = &self.apple_touch_icon {
            let dest = output.join("apple-touch-icon.png");
            fs::write(&dest, bytes)
                .with_context(|| format!("writing Web apple-touch-icon {}", dest.display()))?;
        }
        Ok(())
    }

    pub(super) fn html_head_links(&self) -> String {
        let mut links = String::new();
        if let Some(icon) = &self.icon {
            let _ = writeln!(
                links,
                r#"<link rel="icon" type="{}" href="./{}">"#,
                icon.format.mime_type(),
                icon.format.file_name()
            );
        }
        if self.apple_touch_icon.is_some() {
            links.push_str("<link rel=\"apple-touch-icon\" href=\"./apple-touch-icon.png\">\n");
        }
        links
    }
}

fn read_web_icon(root: &Path, relative: &str) -> Result<WebIcon> {
    let path = root.join(relative);
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    let format = match extension.as_deref() {
        Some("svg") => WebIconFormat::Svg,
        Some("png") => WebIconFormat::Png,
        Some("ico") => WebIconFormat::Ico,
        _ => bail!(
            "Web icon {} must use an .svg, .png, or .ico extension",
            path.display()
        ),
    };
    let bytes = fs::read(&path).with_context(|| format!("reading Web icon {}", path.display()))?;
    match format {
        WebIconFormat::Svg => {
            let text = std::str::from_utf8(&bytes)
                .with_context(|| format!("Web SVG icon {} is not valid UTF-8", path.display()))?;
            ensure!(
                text.contains("<svg"),
                "Web SVG icon {} does not contain an <svg> root element",
                path.display()
            );
        }
        WebIconFormat::Png => {
            ensure!(
                bytes.starts_with(PNG_MAGIC),
                "Web PNG icon {} is not a valid PNG",
                path.display()
            );
        }
        WebIconFormat::Ico => {
            ensure!(
                bytes.starts_with(ICO_MAGIC),
                "Web ICO icon {} is not a valid ICO",
                path.display()
            );
        }
    }
    Ok(WebIcon { format, bytes })
}

fn read_png(root: &Path, relative: &str, label: &str) -> Result<Vec<u8>> {
    let path = root.join(relative);
    let bytes = fs::read(&path).with_context(|| format!("reading {label} {}", path.display()))?;
    ensure!(
        bytes.starts_with(PNG_MAGIC),
        "{label} {} is not a valid PNG",
        path.display()
    );
    Ok(bytes)
}
