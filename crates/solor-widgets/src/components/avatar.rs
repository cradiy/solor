//! User and team [`Avatar`] badges with image rendering, Unicode initials fallback,
//! presence status dot, and overlapping [`AvatarGroup`] overflow stacks.
use std::rc::Rc;

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, ImageSource, IntoElement, Length, Pixels,
    ReadContext, Render, Rgba, SharedString, StyleRefinement, Styled, div, image, px,
    semantics::Role,
    style::{Background, BorderStyle, ObjectFit, Property},
    text,
};

use crate::{
    appearance::{
        AvatarSpec, AvatarStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime,
        resolve_widget_theme,
    },
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::ControlSize,
};

type AvatarStyleHook = Rc<dyn Fn(&mut AvatarStyle, &ReadContext<'_>) -> Result<()>>;
type AvatarDecorator = Box<dyn FnOnce(Div, &mut Context<'_>) -> Result<AnyElement>>;

/// Outer corner geometry of an [`Avatar`] or [`AvatarGroup`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AvatarShape {
    /// Circular badge (`radius = 999px`).
    #[default]
    Circle,
    /// Softly rounded square badge.
    Rounded,
}

/// Optional presence indicator dot displayed on the corner of an [`Avatar`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AvatarStatus {
    /// Active / available presence.
    Online,
    /// Do not disturb / busy presence.
    Busy,
    /// Idle / away presence.
    Away,
    /// Disconnected / offline presence.
    Offline,
}

impl AvatarStatus {
    fn color_from(self, style: &AvatarStyle) -> Rgba {
        match self {
            Self::Online => style.status_online,
            Self::Busy => style.status_busy,
            Self::Away => style.status_away,
            Self::Offline => style.status_offline,
        }
    }
}

/// Extracts up to two uppercase Unicode initials from a display `name`.
pub(crate) fn extract_initials(name: &str) -> SharedString {
    let words: Vec<&str> = name
        .split(|c: char| c.is_whitespace() || c == '-' || c == '_')
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() {
        return SharedString::from("");
    }
    let mut out = String::new();
    if let Some(first) = words[0].chars().next() {
        for up in first.to_uppercase() {
            out.push(up);
        }
    }
    if words.len() > 1
        && let Some(last) = words[words.len() - 1].chars().next()
    {
        for up in last.to_uppercase() {
            out.push(up);
        }
    }
    SharedString::from(out)
}

pub(crate) fn compute_group_counts(total: usize, max_visible: usize) -> (usize, usize) {
    if max_visible == 0 {
        return (0, total);
    }
    let shown = total.min(max_visible);
    let overflow = total.saturating_sub(shown);
    (shown, overflow)
}

/// Circular or rounded-square user/entity badge supporting bitmap images, Unicode initials,
/// fallback icons, and presence status indicators.
pub struct Avatar {
    name: Option<Property<SharedString>>,
    initials: Option<Property<SharedString>>,
    image: Option<ImageSource>,
    icon: Option<IconSource>,
    shape: AvatarShape,
    status: Option<AvatarStatus>,
    accessible_label: Option<Property<SharedString>>,
    size: ControlSize,
    variant: Option<String>,
    icons: WidgetIcons,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<AvatarStyleHook>,
    decorator: Option<AvatarDecorator>,
}

impl Avatar {
    /// Creates an empty [`Avatar`] rendering a neutral icon fallback unless configured.
    pub fn new() -> Self {
        Self {
            name: None,
            initials: None,
            image: None,
            icon: None,
            shape: AvatarShape::Circle,
            status: None,
            accessible_label: None,
            size: ControlSize::Md,
            variant: None,
            icons: WidgetIcons::default(),
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            decorator: None,
        }
    }

    /// Creates an [`Avatar`] deriving fallback initials and default accessible label from `name`.
    pub fn from_name(name: impl Into<Property<SharedString>>) -> Self {
        Self::new().name(name)
    }

    /// Sets the display name used to extract fallback initials and default accessible label.
    pub fn name(mut self, name: impl Into<Property<SharedString>>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Overrides derived initials with explicit fallback text.
    pub fn initials(mut self, initials: impl Into<Property<SharedString>>) -> Self {
        self.initials = Some(initials.into());
        self
    }

    /// Sets an image source layered above the initials/icon fallback.
    pub fn image(mut self, source: impl Into<ImageSource>) -> Self {
        self.image = Some(source.into());
        self
    }

    /// Sets a custom fallback icon used when neither image nor initials are displayed.
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Sets [`AvatarShape::Circle`] (default) or [`AvatarShape::Rounded`].
    pub fn shape(mut self, shape: AvatarShape) -> Self {
        self.shape = shape;
        self
    }

    /// Displays an optional [`AvatarStatus`] presence dot on the bottom-right corner.
    pub fn status(mut self, status: AvatarStatus) -> Self {
        self.status = Some(status);
        self
    }

    /// Overrides the semantic label exposed under `Role::Image`.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Applies a [`ControlSize`] preset (`Sm` `26px`, `Md` `34px`, or `Lg` `44px`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Selects a named variant (`"default"`, `"subtle"`, `"primary"`, `"accent"`, or `"bordered"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Overrides widget icons.
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] used by this widget.
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`AvatarStyle`] for this instance (Layer 3).
    pub fn style_with(mut self, f: impl Fn(&mut AvatarStyle) + 'static) -> Self {
        self.style_hook = Some(Rc::new(move |style, _| {
            f(style);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`AvatarStyle`] with reactive signal access (Layer 3).
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut AvatarStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Wraps or transforms the root avatar container after styling (Layer 4).
    pub fn decorate(
        mut self,
        decorator: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(decorator));
        self
    }
}

impl Default for Avatar {
    fn default() -> Self {
        Self::new()
    }
}

impl Styled for Avatar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for Avatar {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_rt = resolve_widget_theme(cx, self.theme);
        let resolved_icons = resolve_icons(cx, &self.icons);

        let variant = self.variant;
        let size = self.size;
        let shape = self.shape;
        let style_hook = self.style_hook;
        let style_sig = cx
            .derived(move |r| {
                let spec = AvatarSpec {
                    variant: variant.as_deref(),
                    size,
                    shape,
                };
                let mut st = match theme_rt {
                    Some(rt) => r.read(rt.state_signal())?.theme.avatar_style(spec),
                    None => UnstyledTheme.avatar_style(spec),
                };
                if let Some(hook) = &style_hook {
                    hook(&mut st, r)?;
                }
                Ok(st)
            })
            .expect("avatar style");

        let has_initials_or_name = self.initials.is_some() || self.name.is_some();
        let initials_prop = self.initials;
        let name_prop = self.name;
        let fallback_text = cx
            .derived({
                let initials_prop = initials_prop.clone();
                let name_prop = name_prop.clone();
                move |r| {
                    if let Some(prop) = &initials_prop {
                        return Ok(r.read_prop(prop)?);
                    }
                    if let Some(prop) = &name_prop {
                        let name = r.read_prop(prop)?;
                        return Ok(extract_initials(name.as_str()));
                    }
                    Ok(SharedString::from(""))
                }
            })
            .expect("avatar fallback text");

        let a11y_label_prop = self.accessible_label;
        let a11y_label = cx
            .derived(move |r| {
                if let Some(prop) = &a11y_label_prop {
                    return Ok(r.read_prop(prop)?);
                }
                if let Some(prop) = &name_prop {
                    return Ok(r.read_prop(prop)?);
                }
                if let Some(prop) = &initials_prop {
                    return Ok(r.read_prop(prop)?);
                }
                Ok(SharedString::from("Avatar"))
            })
            .expect("avatar label");

        let has_text = cx
            .read(fallback_text)
            .map(|s| !s.is_empty())
            .unwrap_or(false);

        let fallback_child = if has_text || has_initials_or_name {
            text(Property::from_signal(fallback_text, Clone::clone))
                .whitespace_nowrap()
                .text_color(Property::from_signal(style_sig, |st| st.fallback_fg))
                .text_size(Property::from_signal(style_sig, |st| {
                    AbsoluteLength::from(st.fallback_font_size)
                }))
                .font_weight(Property::from_signal(style_sig, |st| {
                    st.fallback_font_weight
                }))
                .into_element()
        } else {
            let fg_sig = cx
                .derived(move |r| Ok(r.read(style_sig)?.fallback_fg))
                .expect("avatar icon fg");
            let source = self
                .icon
                .unwrap_or_else(|| resolved_icons.resolve(BuiltinIcon::Info));
            source.render(
                &IconContext {
                    size: Property::from_signal(style_sig, |st| Length::from(st.icon_size)),
                    color: fg_sig,
                },
                cx,
            )
        };

        let mut frame = div()
            .w_full()
            .h_full()
            .relative()
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .bind_base_style(style_sig, true, |st, s| {
                s.rounded(st.radius)
                    .bg(Background::Fixed(st.bg.clone()))
                    .border(st.border_width)
                    .border_style(st.border_style)
                    .border_color(st.border_color)
            })
            .child(fallback_child);

        if let Some(src) = self.image {
            frame = frame.child(
                image(src)
                    .absolute()
                    .inset(px(0.0))
                    .w_full()
                    .h_full()
                    .object_fit(ObjectFit::Cover)
                    .opacity(Property::from_signal(style_sig, |st| st.image_opacity)),
            );
        }

        let status_dot = self.status.map(|status| {
            div()
                .absolute()
                .bottom(px(-1.0))
                .right(px(-1.0))
                .rounded(px(999.0))
                .border_style(BorderStyle::Solid)
                .bind_base_style(style_sig, true, move |st, s| {
                    s.w(st.status_size)
                        .h(st.status_size)
                        .bg(Background::from(status.color_from(st)))
                        .border(st.status_ring_width)
                        .border_color(st.status_ring_color)
                })
        });

        let mut root = div()
            .relative()
            .flex()
            .flex_shrink(0.0)
            .role(Role::Image)
            .label(Property::from_signal(a11y_label, Clone::clone))
            .bind_base_style(style_sig, true, |st, s| {
                s.w(st.size).h(st.size).opacity(st.opacity)
            })
            .child(frame)
            .when_some(status_dot, |d, dot| d.child(dot));

        root.style().refine(&self.user_style);
        if let Some(decorator) = self.decorator {
            match decorator(root, cx) {
                Ok(el) => el,
                Err(_) => div().into_element(),
            }
        } else {
            root.into_element()
        }
    }
}

/// Horizontal overlapping stack of [`Avatar`] items with an automatic `+{n}` overflow badge.
pub struct AvatarGroup {
    avatars: Vec<Avatar>,
    max_visible: usize,
    overlap: Pixels,
    size: ControlSize,
    shape: AvatarShape,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<AvatarStyleHook>,
    decorator: Option<AvatarDecorator>,
}

impl AvatarGroup {
    /// Creates an [`AvatarGroup`] displaying up to 4 avatars before showing an overflow count.
    pub fn new(avatars: impl IntoIterator<Item = Avatar>) -> Self {
        Self {
            avatars: avatars.into_iter().collect(),
            max_visible: 4,
            overlap: px(8.0),
            size: ControlSize::Md,
            shape: AvatarShape::Circle,
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            decorator: None,
        }
    }

    /// Sets the maximum number of individual avatars shown before collapsing remaining items into `+{n}`.
    pub fn max_visible(mut self, max: usize) -> Self {
        self.max_visible = max;
        self
    }

    /// Sets horizontal overlap between adjacent badges in logical pixels (defaults to `8px`).
    pub fn overlap(mut self, overlap: Pixels) -> Self {
        self.overlap = overlap.max(px(0.0));
        self
    }

    /// Applies a uniform [`ControlSize`] to all child avatars and the overflow badge.
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Applies a uniform [`AvatarShape`] to all child avatars and the overflow badge.
    pub fn shape(mut self, shape: AvatarShape) -> Self {
        self.shape = shape;
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] used by this group.
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`AvatarStyle`] used for group rings and overflow badge (Layer 3).
    pub fn style_with(mut self, f: impl Fn(&mut AvatarStyle) + 'static) -> Self {
        self.style_hook = Some(Rc::new(move |style, _| {
            f(style);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`AvatarStyle`] with reactive signal access (Layer 3).
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut AvatarStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Wraps or transforms the root group container after styling (Layer 4).
    pub fn decorate(
        mut self,
        decorator: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(decorator));
        self
    }
}

impl Styled for AvatarGroup {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for AvatarGroup {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_rt = resolve_widget_theme(cx, self.theme);
        let size = self.size;
        let shape = self.shape;
        let style_hook = self.style_hook;

        let style_sig = cx
            .derived(move |r| {
                let spec = AvatarSpec {
                    variant: None,
                    size,
                    shape,
                };
                let mut st = match theme_rt {
                    Some(rt) => r.read(rt.state_signal())?.theme.avatar_style(spec),
                    None => UnstyledTheme.avatar_style(spec),
                };
                if let Some(hook) = &style_hook {
                    hook(&mut st, r)?;
                }
                Ok(st)
            })
            .expect("avatar group style");

        let (shown, overflow) = compute_group_counts(self.avatars.len(), self.max_visible);
        let overlap = self.overlap;
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .role(Role::Group)
            .label(format!("{} members", self.avatars.len()));

        for (idx, mut avatar) in self.avatars.into_iter().take(shown).enumerate() {
            avatar = avatar.size(self.size).shape(self.shape);
            if let Some(rt) = self.theme {
                avatar = avatar.theme(rt);
            }

            let wrapped = div()
                .flex()
                .flex_shrink(0.0)
                .border_style(BorderStyle::Solid)
                .bind_base_style(style_sig, true, |st, s| {
                    s.rounded(st.radius)
                        .border(st.group_ring_width)
                        .border_color(st.group_ring_color)
                })
                .when(idx > 0, |d| d.ml(px(-overlap.get())))
                .child(avatar);
            row = row.child(wrapped);
        }

        if overflow > 0 {
            let overflow_badge = div()
                .flex()
                .flex_shrink(0.0)
                .items_center()
                .justify_center()
                .border_style(BorderStyle::Solid)
                .bind_base_style(style_sig, true, |st, s| {
                    s.w(st.size)
                        .h(st.size)
                        .rounded(st.radius)
                        .bg(Background::Fixed(st.overflow_bg.clone()))
                        .border(st.group_ring_width)
                        .border_color(st.group_ring_color)
                })
                .when(shown > 0, |d| d.ml(px(-overlap.get())))
                .role(Role::Label)
                .label(format!("{overflow} more"))
                .child(
                    text(format!("+{overflow}"))
                        .whitespace_nowrap()
                        .text_color(Property::from_signal(style_sig, |st| st.overflow_fg))
                        .text_size(Property::from_signal(style_sig, |st| {
                            AbsoluteLength::from(st.overflow_font_size)
                        }))
                        .font_weight(Property::from_signal(style_sig, |st| {
                            st.overflow_font_weight
                        })),
                );
            row = row.child(overflow_badge);
        }

        row.style().refine(&self.user_style);
        if let Some(decorator) = self.decorator {
            match decorator(row, cx) {
                Ok(el) => el,
                Err(_) => div().into_element(),
            }
        } else {
            row.into_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{compute_group_counts, extract_initials};

    #[test]
    fn extract_initials_handles_ascii_hyphen_unicode_and_whitespace() {
        assert_eq!(extract_initials("Ada Lovelace").as_str(), "AL");
        assert_eq!(extract_initials("grace").as_str(), "G");
        assert_eq!(extract_initials("Jean-Luc Picard").as_str(), "JP");
        assert_eq!(extract_initials("  mary   jane  watson ").as_str(), "MW");
        assert_eq!(extract_initials("张伟").as_str(), "张");
        assert_eq!(extract_initials("   ").as_str(), "");
    }

    #[test]
    fn compute_group_counts_handles_zero_and_overflow() {
        assert_eq!(compute_group_counts(5, 3), (3, 2));
        assert_eq!(compute_group_counts(3, 4), (3, 0));
        assert_eq!(compute_group_counts(4, 0), (0, 4));
    }
}
