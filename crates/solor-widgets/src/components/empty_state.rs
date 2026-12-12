//! Centered placeholder [`EmptyState`] card with icon or custom illustration, title,
//! supporting description, and call-to-action controls.
use std::rc::Rc;

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, IntoElement, Length, ReadContext, Render,
    SharedString, StyleRefinement, Styled, div, px,
    semantics::Role,
    style::{Background, BorderStyle, Property, TextAlign},
    text,
};

use crate::{
    appearance::{
        EmptyStateSpec, EmptyStateStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime,
        resolve_widget_theme,
    },
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::ControlSize,
};

type EmptyStateStyleHook = Rc<dyn Fn(&mut EmptyStateStyle, &ReadContext<'_>) -> Result<()>>;
type EmptyStateDecorator = Box<dyn FnOnce(Div, &mut Context<'_>) -> Result<AnyElement>>;

/// Centered placeholder block shown when a table, search, or view has no content.
pub struct EmptyState {
    title: Property<SharedString>,
    description: Option<Property<SharedString>>,
    icon: Option<IconSource>,
    illustration: Option<AnyElement>,
    actions: Vec<AnyElement>,
    size: ControlSize,
    variant: Option<String>,
    icons: WidgetIcons,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<EmptyStateStyleHook>,
    decorator: Option<EmptyStateDecorator>,
}

impl EmptyState {
    /// Creates an [`EmptyState`] displaying `title` and a neutral default icon badge.
    pub fn new(title: impl Into<Property<SharedString>>) -> Self {
        Self {
            title: title.into(),
            description: None,
            icon: None,
            illustration: None,
            actions: Vec::new(),
            size: ControlSize::Md,
            variant: None,
            icons: WidgetIcons::default(),
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            decorator: None,
        }
    }

    /// Sets explanatory copy rendered below the title.
    pub fn description(mut self, description: impl Into<Property<SharedString>>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets the icon shown inside the centered circular badge (ignored if [`Self::illustration`] is set).
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Replaces the default icon badge with an arbitrary illustration element.
    pub fn illustration(mut self, element: impl IntoElement + 'static) -> Self {
        self.illustration = Some(element.into_element());
        self
    }

    /// Appends an action element (such as a primary or secondary [`super::Button`]).
    pub fn action(mut self, action: impl IntoElement + 'static) -> Self {
        self.actions.push(action.into_element());
        self
    }

    /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Selects a named variant (`"default"`, `"card"`, or `"dashed"`).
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

    /// Customizes the resolved [`EmptyStateStyle`] for this instance (Layer 3).
    pub fn style_with(mut self, f: impl Fn(&mut EmptyStateStyle) + 'static) -> Self {
        self.style_hook = Some(Rc::new(move |style, _| {
            f(style);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`EmptyStateStyle`] with reactive signal access (Layer 3).
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut EmptyStateStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Wraps or transforms the root empty-state container after styling (Layer 4).
    pub fn decorate(
        mut self,
        decorator: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(decorator));
        self
    }
}

impl Styled for EmptyState {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for EmptyState {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_rt = resolve_widget_theme(cx, self.theme);
        let resolved_icons = resolve_icons(cx, &self.icons);

        let variant = self.variant;
        let size = self.size;
        let style_hook = self.style_hook;
        let style_sig = cx
            .derived(move |r| {
                let spec = EmptyStateSpec {
                    variant: variant.as_deref(),
                    size,
                };
                let mut st = match theme_rt {
                    Some(rt) => r.read(rt.state_signal())?.theme.empty_state_style(spec),
                    None => UnstyledTheme.empty_state_style(spec),
                };
                if let Some(hook) = &style_hook {
                    hook(&mut st, r)?;
                }
                Ok(st)
            })
            .expect("empty state style");

        let icon_fg = cx
            .derived(move |r| Ok(r.read(style_sig)?.icon_fg))
            .expect("empty state icon fg");

        let visual_header = if let Some(illustration) = self.illustration {
            illustration
        } else {
            let source = self
                .icon
                .unwrap_or_else(|| resolved_icons.resolve(BuiltinIcon::Info));
            let glyph = source.render(
                &IconContext {
                    size: Property::from_signal(style_sig, |st| Length::from(st.icon_glyph_size)),
                    color: icon_fg,
                },
                cx,
            );
            div()
                .flex()
                .flex_shrink(0.0)
                .items_center()
                .justify_center()
                .bind_base_style(style_sig, true, |st, s| {
                    s.w(st.icon_box_size)
                        .h(st.icon_box_size)
                        .rounded(st.icon_radius)
                        .bg(Background::Fixed(st.icon_bg.clone()))
                        .border(st.icon_border_width)
                        .border_style(if st.icon_border_width.get() > 0.0 {
                            BorderStyle::Solid
                        } else {
                            BorderStyle::None
                        })
                        .border_color(st.icon_border_color)
                })
                .child(glyph)
                .into_element()
        };

        let mut text_group = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(5.0))
            .max_w(px(420.0))
            .child(
                text(self.title.clone())
                    .text_align(TextAlign::Center)
                    .text_color(Property::from_signal(style_sig, |st| st.title_fg))
                    .text_size(Property::from_signal(style_sig, |st| {
                        AbsoluteLength::from(st.title_font_size)
                    }))
                    .font_weight(Property::from_signal(style_sig, |st| st.title_font_weight)),
            );

        if let Some(desc_prop) = self.description {
            text_group = text_group.child(
                text(desc_prop)
                    .text_align(TextAlign::Center)
                    .text_color(Property::from_signal(style_sig, |st| st.description_fg))
                    .text_size(Property::from_signal(style_sig, |st| {
                        AbsoluteLength::from(st.description_font_size)
                    }))
                    .font_weight(Property::from_signal(style_sig, |st| {
                        st.description_font_weight
                    })),
            );
        }

        let actions_row = (!self.actions.is_empty()).then(|| {
            let mut row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_center()
                .pt(px(2.0))
                .gap(Property::from_signal(style_sig, |st| {
                    AbsoluteLength::from(st.actions_gap)
                }));
            for action in self.actions {
                row = row.child(action);
            }
            row
        });

        let mut root = div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .role(Role::Region)
            .label(self.title)
            .bind_base_style(style_sig, true, |st, s| {
                s.pt(st.padding.top)
                    .pr(st.padding.right)
                    .pb(st.padding.bottom)
                    .pl(st.padding.left)
                    .gap(st.gap)
                    .rounded(st.radius)
                    .border(st.border_width)
                    .border_style(st.border_style)
                    .border_color(st.border_color)
                    .bg(Background::Fixed(st.bg.clone()))
                    .opacity(st.opacity)
            })
            .child(visual_header)
            .child(text_group)
            .when_some(actions_row, |d, row| d.child(row));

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
