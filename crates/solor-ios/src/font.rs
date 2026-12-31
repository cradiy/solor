//! iOS system interface font discovery.
use objc2_foundation::MainThreadMarker;
use objc2_ui_kit::UIFont;
use std::sync::OnceLock;

/// Returns the system UI font family name for iOS when available in font discovery.
pub fn system_ui_font() -> Option<String> {
    static FAMILY: OnceLock<Option<String>> = OnceLock::new();
    FAMILY
        .get_or_init(|| {
            if MainThreadMarker::new().is_none() {
                return Some("Helvetica Neue".to_owned());
            }
            let font = UIFont::systemFontOfSize(17.0);
            #[allow(unsafe_code)]
            // SAFETY: `font` is a valid `UIFont` returned by `systemFontOfSize:` on the main thread.
            let name = unsafe { font.familyName() }.to_string();
            if name.starts_with('.') || name.is_empty() {
                // Internal `.SFUI` / `.AppleSystemUIFont` aliases are not exposed directly via fontdb.
                Some("Helvetica Neue".to_owned())
            } else {
                Some(name)
            }
        })
        .clone()
}
