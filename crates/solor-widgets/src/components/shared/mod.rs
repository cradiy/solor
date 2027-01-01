//! Shared motion, selection binding, key-context, and shortcut helpers for `solor-widgets`.
use solor::{Edges, Length, layout::Size, px};

mod binding;
mod motion;
mod popup;
mod tactile;

pub use binding::{
    IntoSelectionValue, IntoValueBinding, SelectionValue, ShortcutHint, ValueBinding, key_context,
};
pub(crate) use motion::{
    FrameClock, SPRING_BUTTON_PRESS_IN, SPRING_BUTTON_PRESS_OUT, SPRING_DRAG, SPRING_FOLLOW,
    SPRING_HOVER_X, SPRING_HOVER_Y, SPRING_PRESS, SpringState, ValueTransition, arc_points,
    circle_points, cubic_bezier_1d, lerp_f32, rubber_band, scale_fill_alpha, smoothstep,
    stagger_item_reveal,
};
pub(crate) use popup::{
    EntranceMotion, PopupMorphSpring, PopupMorphTarget, PopupOpeningMode, SpringOverlayMotion,
    paint_morphed_surface_chrome, placement_entrance_transform, relative_trigger_box,
};
pub(crate) use tactile::{
    ActiveIndicatorMotion, ButtonPullState, PILL_TRACK_SWELL_X, PILL_TRACK_SWELL_Y, PillLensSpring,
    attach_glass_cap, pill_lens_crossfade, pill_lens_deformed_scale,
    pill_thumb_lens_deformed_scale,
};

pub(crate) fn fit_control_to_row(
    cell: Size,
    height: &mut Length,
    min_height: &mut Length,
    padding: &mut Edges,
) {
    *height = cell.height.into();
    *min_height = cell.height.into();
    padding.top = px(0.);
    padding.bottom = px(0.);
}
