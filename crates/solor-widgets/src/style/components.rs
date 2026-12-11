//! Component recipe registry and static recipe contracts independent of theme palettes.
use std::collections::BTreeMap;

use crate::{
    style::Recipe,
    theme::{ResolveContext, StyleError, Theme},
};

/// Static contract declaring a component recipe's canonical name and supported sub-parts.
///
/// Design packs must provide every contract in [`CORE_RECIPE_CONTRACTS`], and each recipe's
/// declared `parts` must be a subset of `allowed_parts` so typos fail during
/// [`crate::DesignPack::validate`] rather than at widget render time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecipeContract {
    /// Canonical recipe identifier looked up by the widget (for example `"button"`).
    pub name: &'static str,
    /// Full set of sub-part names the widget knows how to resolve.
    pub allowed_parts: &'static [&'static str],
}

/// Contracts for every general-purpose widget shipped by `solor-widgets`.
pub const CORE_RECIPE_CONTRACTS: &[RecipeContract] = &[
    RecipeContract {
        name: "accordion",
        allowed_parts: &["item", "trigger", "chevron", "icon", "title", "content"],
    },
    RecipeContract {
        name: "alert",
        allowed_parts: &["icon", "title", "description", "actions", "close_button"],
    },
    RecipeContract {
        name: "app_bar",
        allowed_parts: &["title"],
    },
    RecipeContract {
        name: "avatar",
        allowed_parts: &["fallback", "image", "status", "overflow"],
    },
    RecipeContract {
        name: "badge",
        allowed_parts: &["label"],
    },
    RecipeContract {
        name: "bottom_sheet",
        allowed_parts: &["backdrop", "handle", "title", "description", "close_button"],
    },
    RecipeContract {
        name: "breadcrumb",
        allowed_parts: &["item", "current", "separator", "icon", "ellipsis"],
    },
    RecipeContract {
        name: "button",
        allowed_parts: &["label", "icon"],
    },
    RecipeContract {
        name: "button_group",
        allowed_parts: &["item", "divider"],
    },
    RecipeContract {
        name: "calendar",
        allowed_parts: &[
            "root",
            "header",
            "nav_button",
            "weekday_header",
            "day_cell",
            "day_label",
            "footer",
        ],
    },
    RecipeContract {
        name: "card",
        allowed_parts: &["title", "subtitle"],
    },
    RecipeContract {
        name: "checkbox",
        allowed_parts: &["indicator", "mark", "label"],
    },
    RecipeContract {
        name: "color_picker",
        allowed_parts: &[
            "area",
            "hue_track",
            "marker",
            "alpha_track",
            "trigger",
            "swatch",
        ],
    },
    RecipeContract {
        name: "combobox",
        allowed_parts: &[
            "popup",
            "group",
            "option",
            "option_description",
            "check",
            "icon",
            "chevron",
            "empty",
        ],
    },
    RecipeContract {
        name: "command_palette",
        allowed_parts: &[
            "backdrop",
            "surface",
            "search",
            "separator",
            "group",
            "item",
            "description",
            "shortcut",
            "icon",
            "empty",
            "footer",
        ],
    },
    RecipeContract {
        name: "date_picker",
        allowed_parts: &[
            "trigger",
            "value",
            "placeholder",
            "icon",
            "clear_button",
            "popup",
        ],
    },
    RecipeContract {
        name: "dialog",
        allowed_parts: &[
            "backdrop",
            "surface",
            "header",
            "title",
            "description",
            "body",
            "footer",
            "close_button",
        ],
    },
    RecipeContract {
        name: "disclosure",
        allowed_parts: &["trigger", "chevron", "icon", "title", "content"],
    },
    RecipeContract {
        name: "divider",
        allowed_parts: &["line", "label"],
    },
    RecipeContract {
        name: "drawer",
        allowed_parts: &[
            "backdrop",
            "surface",
            "header",
            "title",
            "description",
            "body",
            "footer",
            "close_button",
            "resize_handle",
        ],
    },
    RecipeContract {
        name: "empty_state",
        allowed_parts: &["icon", "title", "description", "actions"],
    },
    RecipeContract {
        name: "floating_toolbar",
        allowed_parts: &["item"],
    },
    RecipeContract {
        name: "input",
        allowed_parts: &[
            "label",
            "placeholder",
            "caret",
            "selection",
            "action_button",
            "indicator",
        ],
    },
    RecipeContract {
        name: "list_item",
        allowed_parts: &["overline", "headline", "supporting"],
    },
    RecipeContract {
        name: "menu",
        allowed_parts: &[
            "popup",
            "item",
            "destructive_item",
            "label",
            "shortcut",
            "icon",
            "indicator",
            "chevron",
            "separator",
            "section",
        ],
    },
    RecipeContract {
        name: "navigation_bar",
        allowed_parts: &["item", "indicator"],
    },
    RecipeContract {
        name: "navigation_rail",
        allowed_parts: &["item"],
    },
    RecipeContract {
        name: "number_input",
        allowed_parts: &[
            "input",
            "placeholder",
            "caret",
            "selection",
            "prefix",
            "suffix",
            "stepper",
            "stepper_button",
        ],
    },
    RecipeContract {
        name: "pagination",
        allowed_parts: &["item", "active_item", "nav_button", "ellipsis", "summary"],
    },
    RecipeContract {
        name: "popover",
        allowed_parts: &[
            "popup",
            "header",
            "title",
            "description",
            "body",
            "close_button",
        ],
    },
    RecipeContract {
        name: "progress",
        allowed_parts: &["track", "fill", "label"],
    },
    RecipeContract {
        name: "progress_ring",
        allowed_parts: &["track", "fill", "label"],
    },
    RecipeContract {
        name: "radio",
        allowed_parts: &["item", "indicator", "dot", "label"],
    },
    RecipeContract {
        name: "reorderable_list",
        allowed_parts: &["viewport", "row", "handle", "indicator"],
    },
    RecipeContract {
        name: "scroll_area",
        allowed_parts: &["viewport", "track", "thumb", "corner"],
    },
    RecipeContract {
        name: "search_bar",
        allowed_parts: &[
            "label",
            "placeholder",
            "caret",
            "selection",
            "action_button",
            "indicator",
        ],
    },
    RecipeContract {
        name: "segmented",
        allowed_parts: &["item", "indicator", "icon"],
    },
    RecipeContract {
        name: "select",
        allowed_parts: &[
            "value",
            "placeholder",
            "chevron",
            "popup",
            "option",
            "option_description",
            "check",
            "icon",
            "empty",
        ],
    },
    RecipeContract {
        name: "skeleton",
        allowed_parts: &["block", "line"],
    },
    RecipeContract {
        name: "slider",
        allowed_parts: &["track", "fill", "thumb"],
    },
    RecipeContract {
        name: "split_pane",
        allowed_parts: &["first", "second", "handle", "handle_grip"],
    },
    RecipeContract {
        name: "switch",
        allowed_parts: &["thumb", "label"],
    },
    RecipeContract {
        name: "tab_strip",
        allowed_parts: &[
            "track",
            "tab",
            "tab_icon",
            "tab_label",
            "close_button",
            "divider",
            "add_button",
            "drop_indicator",
            "preview_card",
        ],
    },
    RecipeContract {
        name: "table",
        allowed_parts: &[
            "header",
            "header_cell",
            "resize_handle",
            "row",
            "cell",
            "checkbox",
            "empty",
        ],
    },
    RecipeContract {
        name: "tabs",
        allowed_parts: &["list", "tab", "indicator", "icon", "panel"],
    },
    RecipeContract {
        name: "tag",
        allowed_parts: &["label", "icon", "close_button"],
    },
    RecipeContract {
        name: "tags_input",
        allowed_parts: &[
            "tag",
            "tag_label",
            "tag_remove",
            "input",
            "placeholder",
            "caret",
            "selection",
            "clear_button",
            "popup",
            "group",
            "option",
            "option_description",
            "empty",
        ],
    },
    RecipeContract {
        name: "textarea",
        allowed_parts: &[
            "label",
            "placeholder",
            "caret",
            "selection",
            "action_button",
            "resize_handle",
            "scrollbar",
            "indicator",
        ],
    },
    RecipeContract {
        name: "title_bar",
        allowed_parts: &[
            "leading",
            "center",
            "title",
            "trailing",
            "controls",
            "control_button",
            "close_button",
        ],
    },
    RecipeContract {
        name: "toast",
        allowed_parts: &["message", "description", "icon", "close"],
    },
    RecipeContract {
        name: "tooltip",
        allowed_parts: &["shortcut"],
    },
    RecipeContract {
        name: "tree_view",
        allowed_parts: &[
            "row",
            "chevron",
            "icon",
            "label",
            "badge",
            "indent_guide",
            "checkbox",
            "drop_indicator",
            "empty",
        ],
    },
    RecipeContract {
        name: "year_calendar",
        allowed_parts: &[
            "root",
            "header",
            "nav_button",
            "month_card",
            "month_header",
            "weekday_header",
            "day_cell",
            "event_dot",
        ],
    },
    RecipeContract {
        name: "zoom_view",
        allowed_parts: &["viewport", "content"],
    },
];

/// Registry of component styling recipes keyed by component name (for example `"button"`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ComponentStyles {
    /// Component recipes keyed by stable component identifier.
    pub recipes: BTreeMap<String, Recipe>,
}

impl ComponentStyles {
    /// Creates an empty component style registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces a component recipe under `name`.
    pub fn insert(&mut self, name: impl Into<String>, recipe: Recipe) {
        self.recipes.insert(name.into(), recipe);
    }

    /// Looks up a registered component recipe by `name`.
    pub fn recipe(&self, name: &str) -> Result<&Recipe, StyleError> {
        self.recipes
            .get(name)
            .ok_or_else(|| StyleError::new(name, "unknown component recipe"))
    }

    /// Mutably borrows an existing component recipe by `name`.
    pub fn recipe_mut(&mut self, name: &str) -> Result<&mut Recipe, StyleError> {
        self.recipes
            .get_mut(name)
            .ok_or_else(|| StyleError::new(name, "unknown component recipe"))
    }

    /// Releases spare allocation capacity across all registered component recipes.
    pub fn shrink_to_fit(&mut self) {
        for recipe in self.recipes.values_mut() {
            recipe.shrink_to_fit();
        }
    }

    /// Validates that every contract in `contracts` exists and only declares supported parts.
    pub fn validate_contracts(&self, contracts: &[RecipeContract]) -> Result<(), StyleError> {
        for contract in contracts {
            let recipe = self.recipes.get(contract.name).ok_or_else(|| {
                StyleError::new(
                    contract.name,
                    "missing required core widget recipe in design pack",
                )
            })?;
            for part in &recipe.parts {
                if !contract.allowed_parts.contains(&part.as_str()) {
                    return Err(StyleError::new(
                        format!("{}.parts.{part}", contract.name),
                        "unsupported part for component contract",
                    ));
                }
            }
        }
        Ok(())
    }

    /// Validates every recipe across every mode and style set in `theme`.
    pub fn validate(&self, theme: &Theme) -> Result<(), StyleError> {
        for mode in &theme.modes {
            for style_set in theme.style_sets.keys() {
                let context = ResolveContext::new(theme, mode, style_set)?;
                for (name, recipe) in &self.recipes {
                    recipe
                        .validate(&context)
                        .map_err(|e| StyleError::new(format!("{name}.{}", e.path), e.message))?;
                }
            }
        }
        Ok(())
    }
}
