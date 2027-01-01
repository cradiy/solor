//! Icon slots and scoped overrides for widgets.
use std::rc::Rc;

use solor::{Context, IntoElement, component, provide_context};
pub use solor_icons::{BuiltinIcon, CustomIconBuilder, Icon, IconContext, IconSource, icon};

/// Configurable icon pack for built-in widget icon slots.
///
/// Unspecified slots fall back to the corresponding [`BuiltinIcon`] glyph.
/// Nested [`provide_icons`] scopes and per-widget overrides merge slot-by-slot.
/// Empty icon packs occupy a single pointer (`8 B`) with zero heap allocation.
#[derive(Clone, Default, Debug)]
pub struct WidgetIcons(Option<Rc<Vec<(BuiltinIcon, IconSource)>>>);

impl WidgetIcons {
    /// Returns `true` when no icon slots are overridden.
    pub fn is_empty(&self) -> bool {
        self.0.as_deref().is_none_or(Vec::is_empty)
    }

    /// Overrides `slot` in place with `icon`.
    pub fn set(&mut self, slot: BuiltinIcon, icon: impl Into<IconSource>) {
        let icon = icon.into();
        let entries = Rc::make_mut(self.0.get_or_insert_with(|| Rc::new(Vec::new())));
        if let Some((_, existing)) = entries.iter_mut().find(|(s, _)| *s == slot) {
            *existing = icon;
        } else {
            entries.push((slot, icon));
        }
    }

    /// Overrides the search glyph.
    pub fn search(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::Search, icon);
        self
    }

    /// Overrides the clear button glyph.
    pub fn clear(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::Clear, icon);
        self
    }

    /// Overrides the reveal-password ("show") glyph.
    pub fn password_show(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::Eye, icon);
        self
    }

    /// Overrides the mask-password ("hide") glyph.
    pub fn password_hide(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::EyeOff, icon);
        self
    }

    /// Overrides the resizable text area grip glyph.
    pub fn resize_handle(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::ResizeGrip, icon);
        self
    }

    /// Overrides the checked [`super::Checkbox`] checkmark glyph.
    pub fn check(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::Check, icon);
        self
    }

    /// Overrides the indeterminate [`super::Checkbox`] bar glyph.
    pub fn indeterminate(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::Minus, icon);
        self
    }

    /// Overrides the downward chevron glyph on closed dropdowns.
    pub fn chevron_down(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::ChevronDown, icon);
        self
    }

    /// Overrides the upward chevron glyph on open dropdowns.
    pub fn chevron_up(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::ChevronUp, icon);
        self
    }

    /// Overrides the leftward chevron glyph on previous-page triggers.
    pub fn chevron_left(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::ChevronLeft, icon);
        self
    }

    /// Overrides the rightward chevron glyph on submenu rows.
    pub fn chevron_right(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::ChevronRight, icon);
        self
    }

    /// Overrides the left sidebar glyph.
    pub fn sidebar_left(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::SidebarLeft, icon);
        self
    }

    /// Overrides the minimize caption button glyph on [`super::TitleBar`].
    pub fn window_minimize(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::WindowMinimize, icon);
        self
    }

    /// Overrides the maximize caption button glyph on [`super::TitleBar`].
    pub fn window_maximize(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::WindowMaximize, icon);
        self
    }

    /// Overrides the restore caption button glyph on [`super::TitleBar`] when maximized.
    pub fn window_restore(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::WindowRestore, icon);
        self
    }

    /// Overrides the close caption button glyph on [`super::TitleBar`].
    pub fn window_close(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::WindowClose, icon);
        self
    }

    /// Overrides the add (`+`) glyph used on triggers such as [`super::TabStrip`].
    pub fn plus(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::Plus, icon);
        self
    }

    /// Overrides the informational (`i`) glyph used on [`super::Toast`].
    pub fn info(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::Info, icon);
        self
    }

    /// Overrides the circle checkmark glyph used on [`super::Toast`].
    pub fn circle_check(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::CircleCheck, icon);
        self
    }

    /// Overrides the circle alert (`!`) glyph used on [`super::Toast`].
    pub fn circle_alert(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::CircleAlert, icon);
        self
    }

    /// Overrides the circle cross (`×`) glyph used on [`super::Toast`].
    pub fn circle_x(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::CircleX, icon);
        self
    }

    /// Overrides the circular spinner glyph used on loading [`super::Toast`] entries.
    pub fn loader(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::Loader, icon);
        self
    }

    /// Overrides the calendar glyph used on [`super::DatePicker`] triggers.
    pub fn calendar(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::Calendar, icon);
        self
    }

    /// Returns a copy of `self` with every overridden slot in `overrides` applied on top.
    pub fn merge(&self, overrides: &Self) -> Self {
        match (&self.0, &overrides.0) {
            (_, None) => self.clone(),
            (None, Some(_)) => overrides.clone(),
            (Some(base), Some(over)) => {
                if over.is_empty() {
                    return self.clone();
                }
                if base.is_empty() {
                    return overrides.clone();
                }
                let mut merged = (**base).clone();
                for (slot, icon) in over.iter() {
                    if let Some((_, existing)) = merged.iter_mut().find(|(s, _)| *s == *slot) {
                        *existing = icon.clone();
                    } else {
                        merged.push((*slot, icon.clone()));
                    }
                }
                Self(Some(Rc::new(merged)))
            }
        }
    }

    /// Resolves `slot` to its configured [`IconSource`], or [`IconSource::Builtin`] by default.
    pub fn resolve(&self, slot: BuiltinIcon) -> IconSource {
        if let Some(entries) = self.0.as_deref()
            && let Some((_, icon)) = entries.iter().find(|(s, _)| *s == slot)
        {
            return icon.clone();
        }
        IconSource::Builtin(slot)
    }
}

/// Provides [`WidgetIcons`] overrides for a widget subtree, merging with any outer [`provide_icons`].
pub fn provide_icons(icons: WidgetIcons, child: impl IntoElement + 'static) -> impl IntoElement {
    component(move |cx| {
        let merged = cx
            .use_context::<WidgetIcons>()
            .map_or_else(|| icons.clone(), |parent| parent.merge(&icons));
        provide_context(merged, child)
    })
}

/// Resolves effective [`WidgetIcons`] by layering `overrides` onto the nearest ancestor [`provide_icons`].
pub fn resolve_icons(cx: &Context<'_>, overrides: &WidgetIcons) -> WidgetIcons {
    cx.use_context::<WidgetIcons>()
        .map_or_else(|| overrides.clone(), |parent| parent.merge(overrides))
}
