use super::*;
use solor::ResizeEdge;

#[test]
fn maps_solor_cursors_to_ipados_pointer_styles_and_deduplicates_updates() {
    assert_eq!(map_cursor(Cursor::Default), IosPointerStyle::Default);
    assert_eq!(map_cursor(Cursor::Pointer), IosPointerStyle::Default);
    assert_eq!(map_cursor(Cursor::None), IosPointerStyle::Hidden);
    assert_eq!(map_cursor(Cursor::Text), IosPointerStyle::BeamVertical);
    assert_eq!(
        map_cursor(Cursor::VerticalText),
        IosPointerStyle::BeamHorizontal
    );
    assert_eq!(
        map_cursor(Cursor::Resize(ResizeEdge::Right)),
        IosPointerStyle::Default
    );

    let mut state = PointerCursorState::default();
    assert!(!state.update(Cursor::Default));
    assert!(state.update(Cursor::Text));
    assert_eq!(state.style(), IosPointerStyle::BeamVertical);
    assert!(!state.update(Cursor::Text));
    assert!(state.update(Cursor::None));
    assert_eq!(state.style(), IosPointerStyle::Hidden);
    assert!(state.update(Cursor::Pointer));
    assert_eq!(state.style(), IosPointerStyle::Default);
}
