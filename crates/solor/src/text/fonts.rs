//! Font discovery, registration and retained face data.
use std::{
    collections::HashSet,
    path::Path,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use cosmic_text::{Family, FontSystem, fontdb};

use crate::{
    SharedString,
    layout::{LayoutError, Result},
};

use super::{FontFamily, GenericFontFamily, family::FamilyPreferences};

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "ios")]
mod ios;

/// Font sources and preferences used when creating a UI or text engine.
pub struct Fonts {
    pub(super) db: fontdb::Database,
    pub(super) registered_families: HashSet<SharedString>,
    locale: String,
    preferences: FamilyPreferences,
    pub(super) system_fonts: bool,
}

struct SystemFontsSnapshot {
    faces: Vec<fontdb::FaceInfo>,
    serif: String,
    sans_serif: String,
    cursive: String,
    fantasy: String,
    monospace: String,
}

fn system_fonts_snapshot() -> &'static SystemFontsSnapshot {
    static SYSTEM_FONTS: OnceLock<SystemFontsSnapshot> = OnceLock::new();
    SYSTEM_FONTS.get_or_init(|| {
        let mut fonts = Fonts::empty();
        fonts.db.load_system_fonts();
        #[cfg(target_os = "android")]
        fonts.load_android_system_fonts();
        #[cfg(target_os = "ios")]
        fonts.load_ios_system_fonts();
        SystemFontsSnapshot {
            faces: fonts.db.faces().cloned().collect(),
            serif: fonts.db.family_name(&Family::Serif).to_owned(),
            sans_serif: fonts.db.family_name(&Family::SansSerif).to_owned(),
            cursive: fonts.db.family_name(&Family::Cursive).to_owned(),
            fantasy: fonts.db.family_name(&Family::Fantasy).to_owned(),
            monospace: fonts.db.family_name(&Family::Monospace).to_owned(),
        }
    })
}

impl Fonts {
    /// Uses host fonts alongside any fonts registered by the application.
    pub fn system() -> Self {
        let snapshot = system_fonts_snapshot();
        let mut fonts = Self::empty();
        for face in &snapshot.faces {
            fonts.db.push_face_info(face.clone());
        }
        fonts.db.set_serif_family(snapshot.serif.clone());
        fonts.db.set_sans_serif_family(snapshot.sans_serif.clone());
        fonts.db.set_cursive_family(snapshot.cursive.clone());
        fonts.db.set_fantasy_family(snapshot.fantasy.clone());
        fonts.db.set_monospace_family(snapshot.monospace.clone());
        fonts.system_fonts = true;
        fonts
    }

    /// Creates an isolated collection for application-supplied fonts.
    pub fn empty() -> Self {
        Self {
            db: fontdb::Database::new(),
            registered_families: HashSet::new(),
            preferences: FamilyPreferences::default(),
            system_fonts: false,
            locale: sys_locale::get_locale().unwrap_or_else(|| "en-US".into()),
        }
    }

    /// Registers a font file or collection from memory and returns its first family name.
    pub fn add_font(&mut self, bytes: Vec<u8>) -> Result<SharedString> {
        self.add_shared_font(Arc::new(bytes))
    }

    fn add_shared_font(&mut self, bytes: Arc<Vec<u8>>) -> Result<SharedString> {
        let ids = self.db.load_font_source(fontdb::Source::Binary(bytes));
        let family = ids
            .first()
            .and_then(|id| self.db.face(*id))
            .and_then(|face| face.families.first())
            .map(|(name, _)| SharedString::from(name.as_str()))
            .ok_or(LayoutError::Node("font contains no usable faces"))?;
        self.registered_families.extend(
            ids.into_iter()
                .filter_map(|id| self.db.face(id))
                .flat_map(|face| face.families.iter())
                .map(|(name, _)| SharedString::from(name.as_str())),
        );
        Ok(family)
    }

    /// Installs a font in the host and adds it to this collection on success.
    #[doc(hidden)]
    pub async fn add_font_with_host(
        &mut self,
        bytes: Vec<u8>,
        install: impl AsyncFnOnce(&str, &[u8]) -> anyhow::Result<()>,
    ) -> anyhow::Result<SharedString> {
        let bytes = Arc::new(bytes);
        let mut prepared = Self::empty();
        let family = prepared.add_shared_font(bytes.clone())?;
        install(&family, &bytes).await?;
        for face in prepared.db.faces() {
            self.db.push_face_info(face.clone());
        }
        self.registered_families
            .extend(prepared.registered_families);
        Ok(family)
    }

    /// Reads and registers a font file or collection.
    pub fn load_font(&mut self, path: impl AsRef<Path>) -> anyhow::Result<SharedString> {
        Ok(self.add_font(std::fs::read(path)?)?)
    }

    /// Returns the sorted family names available for explicit selection.
    pub fn families(&self) -> Vec<&str> {
        let mut names: Vec<_> = self
            .db
            .faces()
            .flat_map(|f| f.families.iter().map(|(name, _)| name.as_str()))
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// Selects the family inherited by unstyled text.
    pub fn set_default_family(&mut self, family: impl Into<FontFamily>) -> Result<()> {
        let family = family.into();
        if let FontFamily::Named(name) = &family {
            self.check_family(name)?;
        }
        self.preferences.default = family;
        Ok(())
    }

    /// Maps a generic category to a literal name for primary and fallback selection.
    /// Passing `None` restores platform resolution for that category.
    pub fn set_generic_font_family(
        &mut self,
        family: GenericFontFamily,
        name: Option<SharedString>,
    ) {
        if let Some(name) = name {
            self.preferences.generics.insert(family, name);
        } else {
            self.preferences.generics.remove(&family);
        }
    }

    fn check_family(&self, family: &str) -> Result<()> {
        if self
            .db
            .faces()
            .any(|f| f.families.iter().any(|(name, _)| name == family))
        {
            Ok(())
        } else {
            Err(LayoutError::Node("unknown font family"))
        }
    }

    pub(super) fn apply_platform_family(&mut self, provider: Option<fn() -> Option<String>>) {
        self.apply_platform_family_name(provider.and_then(|read| read()));
    }

    pub(super) fn apply_platform_family_name(&mut self, name: Option<String>) {
        if self.system_fonts
            && !self
                .preferences
                .generics
                .contains_key(&GenericFontFamily::SystemUi)
            && let Some(name) = name
            && self.check_family(&name).is_ok()
        {
            self.preferences
                .generics
                .insert(GenericFontFamily::SystemUi, name.into());
        }
    }

    /// Overrides the system language used to choose script-specific fallback families.
    pub fn set_locale(&mut self, locale: impl Into<String>) {
        self.locale = locale.into();
    }

    fn missing_alias(
        &self,
        category: Family<'_>,
        candidates: &[&'static str],
    ) -> Option<&'static str> {
        // A platform alias can name an uninstalled family.
        if self.check_family(self.db.family_name(&category)).is_ok() {
            return None;
        }
        candidates
            .iter()
            .copied()
            .find(|name| self.check_family(name).is_ok())
    }

    fn resolve_generic_families(&mut self) {
        if let Some(name) = self.missing_alias(
            Family::SansSerif,
            &[
                "Segoe UI",
                "Helvetica Neue",
                "Noto Sans",
                "Cantarell",
                "DejaVu Sans",
                "Liberation Sans",
                "Arial",
            ],
        ) {
            self.db.set_sans_serif_family(name);
        } else if self.db.query(&sans_query()).is_none() {
            let first = self
                .db
                .faces()
                .next()
                .and_then(|f| f.families.first())
                .map(|(name, _)| name.clone());
            if let Some(first) = first {
                self.db.set_sans_serif_family(first);
            }
        }
        if let Some(name) = self.missing_alias(
            Family::Serif,
            &[
                "Noto Serif",
                "DejaVu Serif",
                "Liberation Serif",
                "Times New Roman",
            ],
        ) {
            self.db.set_serif_family(name);
        }
        if let Some(name) =
            self.missing_alias(Family::Cursive, &["Comic Sans MS", "URW Chancery L"])
        {
            self.db.set_cursive_family(name);
        }
        if let Some(name) = self.missing_alias(Family::Fantasy, &["Impact", "Papyrus"]) {
            self.db.set_fantasy_family(name);
        }
        let configured = self.db.family_name(&Family::Monospace);
        if self
            .db
            .faces()
            .any(|f| f.monospaced && f.families.iter().any(|(name, _)| name == configured))
        {
            return;
        }
        let fixed = self
            .db
            .faces()
            .filter(|f| f.monospaced)
            .flat_map(|f| f.families.iter().map(|(name, _)| name))
            .min()
            .cloned();
        if let Some(name) = fixed {
            self.db.set_monospace_family(name);
        }
    }

    pub(super) fn into_system(mut self) -> (FontSystem, FamilyPreferences) {
        self.resolve_generic_families();
        #[cfg(target_os = "android")]
        if self.system_fonts
            && let Some(fallback) = android::fallback()
        {
            return (
                FontSystem::new_with_locale_and_db_and_fallback(self.locale, self.db, fallback),
                self.preferences,
            );
        }
        (
            FontSystem::new_with_locale_and_db(self.locale, self.db),
            self.preferences,
        )
    }
}

pub(super) fn sans_query() -> fontdb::Query<'static> {
    fontdb::Query {
        families: &[Family::SansSerif],
        ..Default::default()
    }
}

/// Immutable face used to shape and rasterize a paragraph's glyphs.
#[derive(Clone, Debug)]
pub struct FontFace {
    pub(super) font: Arc<cosmic_text::Font>,
    index: u32,
    weight: u16,
    key: u64,
    horizontal_bounds: Option<(f32, f32)>,
    pub(super) underline: (f32, f32),
    pub(super) strike: (f32, f32),
}

impl FontFace {
    pub(super) fn new(font: Arc<cosmic_text::Font>, index: u32, weight: u16) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let parsed = ttf_parser::Face::parse(font.data(), index).ok();
        let units = parsed.as_ref().map_or(1., |f| f32::from(f.units_per_em()));
        let underline = super::Stroke::em_metrics(
            parsed.as_ref().and_then(|f| f.underline_metrics()),
            units,
            -0.1,
        );
        let strike = super::Stroke::em_metrics(
            parsed.as_ref().and_then(|f| f.strikeout_metrics()),
            units,
            0.3,
        );
        let horizontal_bounds = parsed.and_then(|face| {
            // The head box covers outlines at the default variation coordinates,
            // and color glyphs can draw transformed layers or bitmaps outside it.
            let raw = face.raw_face();
            if raw.table(ttf_parser::Tag::from_bytes(b"fvar")).is_some()
                || raw.table(ttf_parser::Tag::from_bytes(b"COLR")).is_some()
                || raw.table(ttf_parser::Tag::from_bytes(b"CBDT")).is_some()
                || raw.table(ttf_parser::Tag::from_bytes(b"sbix")).is_some()
            {
                return None;
            }
            let bounds = face.global_bounding_box();
            let units = f32::from(face.units_per_em());
            (bounds.x_min < bounds.x_max).then(|| {
                (
                    f32::from(bounds.x_min) / units,
                    f32::from(bounds.x_max) / units,
                )
            })
        });
        Self {
            horizontal_bounds,
            underline,
            strike,
            font,
            index,
            weight,
            key: NEXT.fetch_add(1, Ordering::Relaxed),
        }
    }
    /// Complete file backing this face, retained for the lifetime of the paragraph.
    pub fn data(&self) -> &[u8] {
        self.font.data()
    }
    /// Face index within its font collection.
    pub fn index(&self) -> u32 {
        self.index
    }
    /// Weight used during shaping, including the weight axis of a variable font.
    pub fn weight(&self) -> u16 {
        self.weight
    }
    /// Horizontal outline bounds in em units relative to the glyph origin, when
    /// the font supplies a box valid for every glyph at the selected weight.
    pub fn horizontal_outline_bounds(&self) -> Option<(f32, f32)> {
        self.horizontal_bounds
    }
    /// Process-local key for raster caches, including the face's weight.
    pub fn cache_key(&self) -> u64 {
        self.key
    }
}

impl PartialEq for FontFace {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
            || (self.index == other.index
                && self.weight == other.weight
                && self.data() == other.data())
    }
}
