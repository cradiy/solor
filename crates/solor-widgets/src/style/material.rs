//! Surface material extension boundaries decoupling optical chrome from foreground content.

/// Application-wide surface material mode, independent of color modes and semantic palettes.
///
/// Additional optical materials can be added without breaking widget APIs.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MaterialMode {
    /// Standard solid or gradient surface rendering without backdrop optical chrome.
    #[default]
    Plain,
}

/// Declarative surface material independent of foreground layout and text.
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Material {
    /// Standard flat or gradient surface without backdrop optical chrome.
    #[default]
    Plain,
}
