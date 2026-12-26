use std::{collections::HashMap, path::PathBuf, sync::OnceLock};

use cosmic_text::{Fallback, PlatformFallback, fontdb};
use unicode_script::Script;

use super::Fonts;

type Face = (PathBuf, u32);
type MatchScript = fn(&str, &str) -> Option<Face>;

struct SystemFonts {
    files: Vec<PathBuf>,
    default: Option<Face>,
    match_script: MatchScript,
    families: OnceLock<HashMap<Face, Family>>,
}

// cosmic-text retains static names in its fallback lists. Borrow the name from
// the process catalog so all windows share it without leaking per-engine strings.
struct Family {
    name: String,
    fallback: OnceLock<&'static str>,
}

static SYSTEM: OnceLock<SystemFonts> = OnceLock::new();

impl Fonts {
    /// Installs the Android host's font catalog before the application entry runs.
    #[doc(hidden)]
    pub fn install_android_system_fonts(
        files: Vec<PathBuf>,
        default: Option<Face>,
        match_script: MatchScript,
    ) {
        let _ = SYSTEM.set(SystemFonts {
            files,
            default,
            match_script,
            families: OnceLock::new(),
        });
    }

    pub(super) fn load_android_system_fonts(&mut self) {
        let Some(system) = SYSTEM.get() else {
            self.db.load_fonts_dir("/system/fonts");
            return;
        };
        for path in &system.files {
            let _ = self.db.load_font_file(path);
        }
        if self.db.is_empty() {
            self.db.load_fonts_dir("/system/fonts");
        }
        if let Some((path, _)) = &system.default
            && !self
                .db
                .faces()
                .any(|face| matches!(&face.source, fontdb::Source::File(file) if file == path))
        {
            let _ = self.db.load_font_file(path);
        }
        let families = system.families.get_or_init(|| {
            self.db
                .faces()
                .filter_map(|face| {
                    let fontdb::Source::File(path) = &face.source else {
                        return None;
                    };
                    let family = Family {
                        name: face.families.first()?.0.clone(),
                        fallback: OnceLock::new(),
                    };
                    Some(((path.clone(), face.index), family))
                })
                .collect()
        });
        if let Some(default) = &system.default
            && let Some(family) = families.get(default)
        {
            self.db.set_sans_serif_family(&family.name);
        }
    }
}

pub(super) fn fallback() -> Option<impl Fallback> {
    SYSTEM.get()
}

impl Fallback for &'static SystemFonts {
    fn common_fallback(&self) -> &[&'static str] {
        PlatformFallback.common_fallback()
    }

    fn forbidden_fallback(&self) -> &[&'static str] {
        PlatformFallback.forbidden_fallback()
    }

    fn script_fallback(&self, script: Script, locale: &str) -> &[&'static str] {
        if let Some(families) = self.families.get()
            && let Some(face) = (self.match_script)(script.short_name(), locale)
            && let Some(family) = families.get(&face)
        {
            let name = family.fallback.get_or_init(|| family.name.as_str());
            return std::slice::from_ref(name);
        }
        PlatformFallback.script_fallback(script, locale)
    }
}
