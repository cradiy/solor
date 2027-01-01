use std::rc::Rc;

use solor::{
    Fill, Rgba,
    layout::Edges,
    px, rgba,
    style::{BorderStyle, Corners},
};
use solor_effects::GlassLight;
use solor_widgets::{
    AccordionItemStyle, AccordionSpec, AccordionStyle, AppBarSpec, AppBarState, AppBarStyle,
    BackdropMotion, ButtonGroupChrome, ButtonGroupItemStyle, ButtonGroupSpec, ButtonGroupState,
    ControlSize, DialogSpec, DialogStyle, DisclosureSpec, DisclosureState, DisclosureStyle,
    FloatingToolbarItemStyle, FloatingToolbarStyle, FocusRingStyle, MenuItemState, MenuItemStyle,
    MenuSpec, MenuStyle, NavigationBarItemStyle, NavigationBarStyle, NavigationItemState,
    PopoverSpec, PopoverStyle, SegmentItemStyle, SegmentState, SegmentedSpec, SegmentedStyle,
    SelectOptionState, SelectOptionStyle, SelectPopupStyle, SelectSpec, SelectTriggerState,
    SelectTriggerStyle, TabItemState, TabItemStyle, TabsSpec, TabsStyle, ToastSpec, ToastStyle,
    TooltipSpec, TooltipStyle, WidgetTheme, color_with_alpha,
};

use crate::{
    LiquidGlassTheme,
    palette::{TRANSPARENT, nav_indicator_fill, pill_indicator_fill, vibrant_selected_accent},
};

fn disclosure_trigger_bg(foreground: Rgba, state: DisclosureState) -> Fill {
    Fill::Solid(if state.disabled {
        TRANSPARENT
    } else if state.pressed {
        color_with_alpha(foreground, 0.08)
    } else if state.hovered {
        color_with_alpha(foreground, 0.04)
    } else {
        TRANSPARENT
    })
}

impl LiquidGlassTheme {
    pub(crate) fn resolve_tabs_style(&self, spec: TabsSpec<'_>) -> TabsStyle {
        let mut style = self.base.tabs_style(spec);
        let is_dark = self.mode.is_dark();

        style.list_padding_x = px(3.0);
        style.list_padding_y = px(3.0);
        style.list_gap = px(2.0);
        style.list_radius = px(999.0);
        style.list_bg = Fill::Solid(TRANSPARENT);
        style.list_divider = TRANSPARENT;
        style.list_shadows = Rc::from([]);
        style.list_backdrop = Some(self.segmented_well_backdrop());
        style.sliding_indicator = true;
        style.indicator_radius = px(999.0);
        style.indicator_bg = Fill::Solid(pill_indicator_fill(is_dark));
        style.indicator_shadows = Rc::clone(&self.pill_indicator_shadows);
        style.indicator_lens_backdrop =
            Some(self.thumb_lens_backdrop(px(13.0), px(7.5), 0.32, 0.04));

        style.panel_padding = px(0.0);
        style.panel_radius = px(0.0);
        style.panel_bg = Fill::Solid(TRANSPARENT);
        style.panel_border_width = px(0.0);
        style.panel_border_style = BorderStyle::None;
        style.panel_border_color = TRANSPARENT;
        style
    }

    pub(crate) fn resolve_tab_item_style(
        &self,
        spec: TabsSpec<'_>,
        state: TabItemState,
    ) -> TabItemStyle {
        let mut style = self.base.tab_item_style(spec, state);
        let p = self.base.neutral_palette();

        style.radius = px(999.0);
        style.bg = Fill::Solid(TRANSPARENT);
        style.font_weight = 600;
        style.indicator_height = px(0.0);
        style.indicator_color = TRANSPARENT;
        style.feedback.state_opacity = 0.0;
        style.feedback.ripple = None;
        if !state.disabled {
            let fg = if state.selected || state.hovered {
                p.foreground
            } else {
                p.foreground_secondary
            };
            style.fg = fg;
            style.icon_color = fg;
        }
        style
    }

    pub(crate) fn resolve_segmented_style(
        &self,
        spec: SegmentedSpec<'_>,
        disabled: bool,
    ) -> SegmentedStyle {
        let mut style = self.base.segmented_style(spec, disabled);
        let is_dark = self.mode.is_dark();

        style.padding_x = px(3.0);
        style.padding_y = px(3.0);
        style.radius = px(999.0);
        style.bg = Fill::Solid(TRANSPARENT);
        style.backdrop = Some(self.segmented_well_backdrop());
        style.border_width = px(0.0);
        style.border_style = BorderStyle::None;
        style.border_color = TRANSPARENT;
        style.divider_width = px(0.0);
        style.indicator_radius = px(999.0);
        style.sliding_indicator = true;

        if !disabled {
            style.indicator_bg = Fill::Solid(pill_indicator_fill(is_dark));
            style.indicator_shadows = Rc::clone(&self.pill_indicator_shadows);
            style.indicator_backdrop = None;
            style.indicator_lens_backdrop = Some(self.segmented_lens_backdrop());
        }
        style
    }

    pub(crate) fn resolve_segment_item_style(
        &self,
        spec: SegmentedSpec<'_>,
        state: SegmentState,
    ) -> SegmentItemStyle {
        let mut style = self.base.segment_item_style(spec, state);
        let p = self.base.neutral_palette();
        style.radius = Corners::all(px(999.0));
        style.font_weight = if state.selected { 600 } else { 500 };
        style.feedback.state_opacity = 0.0;
        style.feedback.ripple = None;
        if !state.disabled {
            style.bg = TRANSPARENT;
            style.fg = p.foreground;
            style.icon_color = p.foreground;
        }
        style
    }

    pub(crate) fn resolve_button_group_chrome(&self) -> ButtonGroupChrome {
        let mut chrome = self.base.button_group_chrome();
        let p = self.base.neutral_palette();

        chrome.gap = px(2.0);
        chrome.padding = Edges::all(px(4.0));
        chrome.radius = px(999.0);
        chrome.bg = Fill::Solid(TRANSPARENT);
        chrome.shadows = Rc::clone(&self.control_shadows);
        chrome.separator_height = px(16.0);
        chrome.separator_color = color_with_alpha(p.foreground, 0.18);
        chrome.backdrop = Some(
            self.interactive_backdrop(self.pill_surface_glass(), GlassLight::studio(), 1.0)
                .with_motion(BackdropMotion::jelly()),
        );
        chrome
    }

    pub(crate) fn resolve_button_group_item_style(
        &self,
        spec: ButtonGroupSpec<'_>,
        state: ButtonGroupState,
    ) -> ButtonGroupItemStyle {
        let mut style = self.base.button_group_item_style(spec, state);
        if !spec.connected_group {
            return style;
        }
        let p = self.base.neutral_palette();
        let is_dark = self.mode.is_dark();
        let (height, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(28.0), px(12.0), px(13.0)),
            ControlSize::Md => (px(32.0), px(14.0), px(14.0)),
            ControlSize::Lg => (px(40.0), px(18.0), px(15.0)),
        };

        style.height = height;
        style.padding_x = pad_x;
        style.font_size = font_size;
        style.font_weight = 600;
        style.radius = Corners::all(px(999.0));
        style.border_width = px(0.0);
        style.border_style = BorderStyle::None;
        style.border_color = TRANSPARENT;
        style.collapse_offset = px(0.0);
        style.shadows = Rc::from([]);
        style.feedback.state_opacity = 0.0;
        style.feedback.ripple = None;
        if state.disabled {
            style.bg = Fill::Solid(TRANSPARENT);
        } else if state.selected {
            style.bg = Fill::Solid(rgba(if is_dark { 0xffffff2e } else { 0xffffffb8 }));
            style.fg = p.foreground;
        } else if state.pressed {
            style.bg = Fill::Solid(color_with_alpha(p.foreground, 0.10));
            style.fg = p.foreground;
        } else if state.hovered {
            style.bg = Fill::Solid(color_with_alpha(p.foreground, 0.06));
            style.fg = p.foreground;
        } else {
            style.bg = Fill::Solid(TRANSPARENT);
            style.fg = p.foreground_secondary;
        }
        style
    }

    pub(crate) fn resolve_app_bar_style(
        &self,
        spec: AppBarSpec<'_>,
        state: AppBarState,
    ) -> AppBarStyle {
        let mut style = self.base.app_bar_style(spec, state);

        style.radius = px(18.0);
        style.bg = Fill::Solid(TRANSPARENT);
        style.border_width = px(0.0);
        style.border_color = TRANSPARENT;
        style.shadows = if state.scrolled {
            Rc::clone(&self.elevation_shadows)
        } else {
            Rc::clone(&self.control_shadows)
        };
        style.backdrop =
            Some(self.backdrop(self.regular_glass(px(18.0)), GlassLight::studio(), 1.0));
        style
    }

    pub(crate) fn resolve_navigation_bar_style(&self) -> NavigationBarStyle {
        let mut style = self.base.navigation_bar_style();
        let is_dark = self.mode.is_dark();

        style.height = px(60.0);
        style.padding_x = px(4.0);
        style.padding_y = px(4.0);
        style.gap = px(4.0);
        style.radius = px(999.0);
        style.bg = Fill::Solid(TRANSPARENT);
        style.border_width = px(0.0);
        style.border_color = TRANSPARENT;
        style.sliding_indicator = true;
        style.indicator_radius = px(999.0);
        style.indicator_bg = Fill::Solid(nav_indicator_fill(is_dark));
        style.indicator_shadows = Rc::from([]);
        style.backdrop = Some(self.pill_track_backdrop(0.32, px(19.0), px(22.5), 0.0));
        style.indicator_lens_backdrop = Some(self.pill_lens_backdrop(px(22.0), px(3.2), 0.36, 0.0));
        style
    }

    pub(crate) fn resolve_navigation_bar_item_style(
        &self,
        state: NavigationItemState,
    ) -> NavigationBarItemStyle {
        let mut style = self.base.navigation_bar_item_style(state);
        let p = self.base.neutral_palette();
        let is_dark = self.mode.is_dark();

        style.padding_x = px(14.0);
        style.padding_y = px(5.0);
        style.gap = px(2.0);
        style.radius = px(999.0);
        style.icon_size = px(23.0);
        style.font_size = px(11.0);
        style.font_weight = 600;
        style.indicator_width = px(0.0);
        style.indicator_height = px(0.0);
        style.indicator_bg = Fill::Solid(TRANSPARENT);
        style.indicator_active = false;
        style.feedback.state_opacity = 0.0;
        style.feedback.ripple = None;

        if !state.disabled {
            style.bg = Fill::Solid(TRANSPARENT);
            if state.selected {
                let active_fg = vibrant_selected_accent(self.accent, is_dark);
                style.fg = active_fg;
                style.icon_color = active_fg;
            } else {
                let idle_fg = if is_dark {
                    Rgba::new(255, 255, 255, 255)
                } else {
                    p.foreground
                };
                style.fg = idle_fg;
                style.icon_color = idle_fg;
            }
        }
        style
    }

    pub(crate) fn resolve_floating_toolbar_style(&self) -> FloatingToolbarStyle {
        let mut style = self.base.floating_toolbar_style();

        style.radius = px(999.0);
        style.bg = Fill::Solid(TRANSPARENT);
        style.border_width = px(0.0);
        style.border_color = TRANSPARENT;
        style.shadows = Rc::clone(&self.elevation_shadows);
        style.backdrop =
            Some(self.backdrop(self.regular_glass(px(999.0)), GlassLight::studio(), 1.0));
        style
    }

    pub(crate) fn resolve_floating_toolbar_item_style(
        &self,
        state: NavigationItemState,
    ) -> FloatingToolbarItemStyle {
        let mut style = self.base.floating_toolbar_item_style(state);
        let p = self.base.neutral_palette();
        let is_dark = self.mode.is_dark();
        style.radius = px(999.0);
        if !state.disabled {
            if state.selected {
                style.bg = Fill::Solid(color_with_alpha(
                    self.accent,
                    if is_dark { 0.24 } else { 0.16 },
                ));
                style.fg = p.primary_foreground;
            } else if state.pressed {
                style.bg = Fill::Solid(color_with_alpha(p.foreground, 0.12));
            } else if state.hovered {
                style.bg = Fill::Solid(color_with_alpha(p.foreground, 0.06));
            } else {
                style.bg = Fill::Solid(TRANSPARENT);
            }
        }
        style
    }

    pub(crate) fn resolve_tooltip_style(&self, spec: TooltipSpec<'_>) -> TooltipStyle {
        let mut style = self.base.tooltip_style(spec);
        let p = self.base.neutral_palette();

        style.radius = px(10.0);
        style.bg = Fill::Solid(TRANSPARENT);
        style.border_width = px(0.0);
        style.border_style = BorderStyle::None;
        style.border_color = TRANSPARENT;
        style.shadows = Rc::clone(&self.control_shadows);
        style.text_color = p.foreground;
        style.font_weight = 500;
        style.shortcut_color = color_with_alpha(p.foreground, 0.68);
        style.backdrop =
            Some(self.backdrop(self.surface_glass(px(10.0)), GlassLight::studio(), 1.0));
        style
    }

    pub(crate) fn resolve_popover_style(&self, spec: PopoverSpec<'_>) -> PopoverStyle {
        let mut style = self.base.popover_style(spec);

        style.radius = px(24.0);
        style.bg = Fill::Solid(TRANSPARENT);
        style.border_width = px(0.0);
        style.border_style = BorderStyle::None;
        style.border_color = TRANSPARENT;
        style.shadows = Rc::clone(&self.elevation_shadows);
        style.backdrop =
            Some(self.backdrop(self.surface_glass(px(24.0)), GlassLight::studio(), 1.0));
        style.spring_motion = true;
        style
    }

    pub(crate) fn resolve_menu_style(&self, spec: MenuSpec<'_>) -> MenuStyle {
        let mut style = self.base.menu_style(spec);
        let p = self.base.neutral_palette();
        let is_dark = self.mode.is_dark();

        style.radius = px(24.0);
        style.padding = Edges::all(px(8.0));
        style.section_px = px(12.0);
        style.section_font_size = px(12.0);
        style.separator_color = color_with_alpha(p.foreground, if is_dark { 0.14 } else { 0.10 });
        style.bg = Fill::Solid(TRANSPARENT);
        style.border_width = px(0.0);
        style.border_style = BorderStyle::None;
        style.border_color = TRANSPARENT;
        style.shadows = Rc::clone(&self.elevation_shadows);
        style.backdrop =
            Some(self.backdrop(self.surface_glass(px(24.0)), GlassLight::studio(), 1.0));
        style.spring_motion = true;
        style
    }

    pub(crate) fn resolve_menu_item_style(
        &self,
        spec: MenuSpec<'_>,
        state: MenuItemState,
    ) -> MenuItemStyle {
        let mut style = self.base.menu_item_style(spec, state);
        let p = self.base.neutral_palette();
        let (min_h, pad_x, font_size, icon_size) = match spec.size {
            ControlSize::Sm => (px(34.0), px(10.0), px(13.5), px(15.5)),
            ControlSize::Md => (px(40.0), px(12.0), px(15.0), px(17.5)),
            ControlSize::Lg => (px(44.0), px(14.0), px(16.0), px(19.0)),
        };
        style.min_height = min_h;
        style.padding_x = pad_x;
        style.gap = px(12.0);
        style.radius = px(12.0);
        style.font_size = font_size;
        style.icon_size = icon_size;
        if !state.disabled {
            if !state.destructive {
                style.icon_fg = p.foreground;
            }
            if state.highlighted || state.hovered {
                style.bg = Fill::Solid(color_with_alpha(self.accent, 0.16));
            } else if state.pressed {
                style.bg = Fill::Solid(color_with_alpha(p.foreground, 0.12));
            } else {
                style.bg = Fill::Solid(TRANSPARENT);
            }
        }
        style
    }

    pub(crate) fn resolve_select_popup_style(&self, spec: SelectSpec<'_>) -> SelectPopupStyle {
        let mut style = self.base.select_popup_style(spec);

        style.padding = Edges::all(px(6.0));
        style.gap = px(2.0);
        style.radius = px(18.0);
        style.bg = Fill::Solid(TRANSPARENT);
        style.border_width = px(0.0);
        style.border_style = BorderStyle::None;
        style.border_color = TRANSPARENT;
        style.shadows = Rc::clone(&self.elevation_shadows);
        style.backdrop =
            Some(self.backdrop(self.surface_glass(px(18.0)), GlassLight::studio(), 1.0));
        style.spring_motion = true;
        style
    }

    pub(crate) fn resolve_select_trigger_style(
        &self,
        spec: SelectSpec<'_>,
        state: SelectTriggerState,
    ) -> SelectTriggerStyle {
        let mut style = self.base.select_trigger_style(spec, state);
        let p = self.base.neutral_palette();

        style.radius = px(999.0);
        style.font_weight = 500;
        if state.disabled {
            style.backdrop = None;
            style.opacity = 1.0;
            style.border_width = px(0.0);
            style.border_style = BorderStyle::None;
            style.border_color = TRANSPARENT;
            style.shadows = Rc::from([]);
            style.bg = Fill::Solid(color_with_alpha(p.surface, 0.45));
            return style;
        }

        style.bg = Fill::Solid(TRANSPARENT);
        let glass = self.pill_surface_glass();
        let light = GlassLight::studio();
        let light = if state.pressed {
            light.press_glow(0.10)
        } else {
            light
        };
        style.backdrop = Some(self.interactive_backdrop(glass, light, 1.0));
        style.shadows = Rc::clone(&self.control_shadows);
        if state.invalid {
            style.border_width = px(1.0);
            style.border_style = BorderStyle::Solid;
            style.border_color = p.error;
        } else {
            style.border_width = px(0.0);
            style.border_style = BorderStyle::None;
            style.border_color = TRANSPARENT;
        }
        if state.focused {
            let ring_c = if state.invalid { p.error } else { self.accent };
            style.focus_ring =
                FocusRingStyle::solid(color_with_alpha(ring_c, 0.28), px(2.5), px(1.0));
        } else {
            style.focus_ring = FocusRingStyle::NONE;
        }
        style
    }

    pub(crate) fn resolve_select_option_style(
        &self,
        spec: SelectSpec<'_>,
        state: SelectOptionState,
    ) -> SelectOptionStyle {
        let mut style = self.base.select_option_style(spec, state);
        let p = self.base.neutral_palette();

        style.radius = px(10.0);
        if !state.disabled {
            style.check_fg = p.primary_foreground;
            if state.highlighted || state.hovered {
                style.bg = Fill::Solid(color_with_alpha(self.accent, 0.16));
                style.fg = p.foreground;
            } else if state.selected {
                style.bg = Fill::Solid(color_with_alpha(p.foreground, 0.08));
                style.fg = p.foreground;
                style.font_weight = 600;
            } else {
                style.bg = Fill::Solid(TRANSPARENT);
            }
        }
        style
    }

    pub(crate) fn resolve_dialog_style(&self, spec: DialogSpec<'_>) -> DialogStyle {
        let mut style = self.base.dialog_style(spec);
        let is_dark = self.mode.is_dark();

        style.backdrop_bg = Fill::Solid(rgba(if is_dark { 0x00000052 } else { 0x00000024 }));
        style.surface_radius = px(32.0);
        style.surface_padding = Edges::all(px(22.0));
        style.title_size = px(17.5);
        style.title_weight = 700;
        style.description_size = px(14.0);
        style.surface_bg = Fill::Solid(TRANSPARENT);
        style.surface_border_width = px(0.0);
        style.surface_border_style = BorderStyle::None;
        style.surface_border_color = TRANSPARENT;
        style.surface_shadows = Rc::clone(&self.elevation_shadows);
        style.surface_backdrop =
            Some(self.backdrop(self.surface_glass(px(32.0)), GlassLight::studio(), 1.0));
        style.spring_motion = true;
        style
    }

    pub(crate) fn resolve_toast_style(&self, spec: ToastSpec<'_>) -> ToastStyle {
        let mut style = self.base.toast_style(spec);
        let p = self.base.neutral_palette();
        let is_dark = self.mode.is_dark();

        style.radius = px(18.0);
        style.bg = Fill::Solid(TRANSPARENT);
        style.border_width = px(0.0);
        style.border_style = BorderStyle::None;
        style.border_color = TRANSPARENT;
        style.shadows = Rc::clone(&self.elevation_shadows);
        style.message_fg = p.foreground;
        style.description_fg = p.foreground_secondary;
        style.close_radius = px(999.0);
        style.close_hover_bg = Fill::Solid(rgba(if is_dark { 0xffffff22 } else { 0x00000010 }));
        style.close_press_bg = Fill::Solid(rgba(if is_dark { 0xffffff32 } else { 0x0000001c }));
        style.backdrop =
            Some(self.backdrop(self.surface_glass(px(18.0)), GlassLight::studio(), 1.0));
        style
    }

    pub(crate) fn resolve_disclosure_style(
        &self,
        spec: DisclosureSpec<'_>,
        state: DisclosureState,
    ) -> DisclosureStyle {
        let mut style = self.base.disclosure_style(spec, state);
        if spec.variant == Some("ghost") {
            return style;
        }
        let p = self.base.neutral_palette();
        let is_dark = self.mode.is_dark();

        style.root_radius = px(18.0);
        style.root_bg = Fill::Solid(TRANSPARENT);
        style.root_border_width = px(0.0);
        style.root_border_style = BorderStyle::None;
        style.root_border_color = TRANSPARENT;
        style.root_shadows = Rc::clone(&self.control_shadows);
        style.root_backdrop =
            Some(self.backdrop(self.tile_glass(px(18.0)), GlassLight::studio(), 1.0));
        style.trigger_radius = px(18.0);
        style.flatten_trigger_bottom_when_open = true;
        style.trigger_bg = disclosure_trigger_bg(p.foreground, state);
        style.content_divider_color = rgba(if is_dark { 0xffffff16 } else { 0x00000010 });
        style
    }

    pub(crate) fn resolve_accordion_style(&self, spec: AccordionSpec<'_>) -> AccordionStyle {
        let mut style = self.base.accordion_style(spec);
        if spec.variant == Some("ghost") {
            return style;
        }
        style.gap = px(10.0);
        style.radius = px(0.0);
        style.bg = Fill::Solid(TRANSPARENT);
        style.backdrop = None;
        style.border_width = px(0.0);
        style.border_style = BorderStyle::None;
        style.border_color = TRANSPARENT;
        style.hide_last_divider = false;
        style
    }

    pub(crate) fn resolve_accordion_item_style(
        &self,
        spec: AccordionSpec<'_>,
        state: DisclosureState,
    ) -> AccordionItemStyle {
        let mut style = self.base.accordion_item_style(spec, state);
        if spec.variant == Some("ghost") {
            return style;
        }
        let p = self.base.neutral_palette();

        style.item_radius = px(18.0);
        style.item_bg = Fill::Solid(TRANSPARENT);
        style.item_border_width = px(0.0);
        style.item_border_style = BorderStyle::None;
        style.item_border_color = TRANSPARENT;
        style.item_divider_width = px(0.0);
        style.item_shadows = Rc::clone(&self.control_shadows);
        style.item_backdrop =
            Some(self.backdrop(self.tile_glass(px(18.0)), GlassLight::studio(), 1.0));
        style.trigger_radius = px(18.0);
        style.flatten_trigger_bottom_when_open = true;
        style.trigger_bg = disclosure_trigger_bg(p.foreground, state);
        style
    }
}
