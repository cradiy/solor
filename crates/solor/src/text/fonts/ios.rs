use std::{
    env,
    path::{Path, PathBuf},
};

use super::Fonts;

const FONT_SUBDIRS: [&str; 5] = [
    "Core",
    "CoreUI",
    "CoreAddition",
    "LanguageSupport",
    "AppFonts",
];

impl Fonts {
    pub(super) fn load_ios_system_fonts(&mut self) {
        let base = ios_fonts_root();
        for subdir in FONT_SUBDIRS {
            let dir = base.join(subdir);
            if dir.is_dir() {
                self.db.load_fonts_dir(&dir);
            }
        }
        if self.db.is_empty() && base.is_dir() {
            self.db.load_fonts_dir(&base);
        }

        // Set standard Apple generic family fallbacks when present in the loaded database.
        if let Some(sans) = self.first_loaded_family(&["Helvetica Neue", "Helvetica", "Arial"]) {
            self.db.set_sans_serif_family(sans);
        }
        if let Some(serif) =
            self.first_loaded_family(&["Times New Roman", "Georgia", "Iowan Old Style"])
        {
            self.db.set_serif_family(serif);
        }
        if let Some(mono) = self.first_loaded_family(&["Menlo", "Courier New", "Courier"]) {
            self.db.set_monospace_family(mono);
        }
        if let Some(cursive) = self.first_loaded_family(&["Snell Roundhand", "Marker Felt"]) {
            self.db.set_cursive_family(cursive);
        }
        if let Some(fantasy) = self.first_loaded_family(&["Papyrus"]) {
            self.db.set_fantasy_family(fantasy);
        }
    }

    fn first_loaded_family(&self, candidates: &[&str]) -> Option<String> {
        for candidate in candidates {
            if self.db.faces().any(|face| {
                face.families
                    .iter()
                    .any(|(name, _)| name.eq_ignore_ascii_case(candidate))
            }) {
                return Some((*candidate).to_owned());
            }
        }
        None
    }
}

fn ios_fonts_root() -> PathBuf {
    for var in ["SIMULATOR_RUNTIME_ROOT", "DYLD_ROOT_PATH"] {
        if let Some(root) = env::var_os(var)
            && !root.is_empty()
        {
            let candidate = Path::new(&root).join("System/Library/Fonts");
            if candidate.is_dir() {
                return candidate;
            }
        }
    }
    PathBuf::from("/System/Library/Fonts")
}
