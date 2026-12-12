use super::AndroidWindow;
use crate::{
    SESSION, bridge,
    ime_edit::{self, TextAction, TextActionEdit, TouchSelection},
};
use anyhow::Result;
use jni::{
    JNIEnv, NativeMethod,
    objects::{JClass, JFloatArray, JObject, JString, JValue},
    sys::{JNI_FALSE, jboolean, jfloat, jint, jintArray, jlong, jobject},
};
use solor::{
    layout::{Origin, Size},
    platform::WindowHandler,
    pointer::ScrollDelta,
    text::{ReadOnlySelectionOp, TextInputAction, TextInputMode, TextInputPurpose, TextInputState},
};
use std::{ffi::c_void, num::NonZeroU64, ptr};

pub(super) fn methods() -> [NativeMethod; 16] {
    [
        bridge::method("imeSession", "()J", session as *mut c_void),
        bridge::method("imeHit", "(FF)Z", hit as *mut c_void),
        bridge::method(
            "textSelectionSession",
            "()J",
            readonly_selection_session as *mut c_void,
        ),
        bridge::method(
            "textSelectionHit",
            "(FF)Z",
            readonly_selection_hit as *mut c_void,
        ),
        bridge::method("imeSelection", "(J)[I", selection as *mut c_void),
        bridge::method("imeTextRevision", "(J)J", text_revision as *mut c_void),
        bridge::method(
            "imeEditor",
            "(JZ)Ldev/solor/android/AndroidImeEditor;",
            editor_info as *mut c_void,
        ),
        bridge::method(
            "imePerformEditorAction",
            "(JI)Z",
            perform_editor_action as *mut c_void,
        ),
        bridge::method(
            "imeAnchor",
            "(JZZ)Ldev/solor/android/AndroidImeAnchor;",
            anchor as *mut c_void,
        ),
        bridge::method(
            "imeHandles",
            "(J)Ldev/solor/android/AndroidTextHandles;",
            handles as *mut c_void,
        ),
        bridge::method("imeSelectAt", "(JFFI)Z", select_at as *mut c_void),
        bridge::method("imeScroll", "(JFF)Z", scroll as *mut c_void),
        bridge::method("imeTextAction", "(JI)Z", text_action as *mut c_void),
        bridge::method(
            "imeContext",
            "(JII)Ldev/solor/android/AndroidImeContext;",
            context as *mut c_void,
        ),
        bridge::method("imeEdit", "(JJILjava/lang/String;II)J", edit as *mut c_void),
        bridge::method(
            "imeReplaceText",
            "(JJIILjava/lang/String;I)J",
            replace_text as *mut c_void,
        ),
    ]
}

fn with_window<T>(action: impl FnOnce(&mut AndroidWindow) -> Result<T>) -> Result<Option<T>> {
    SESSION.with_borrow_mut(|session| {
        session
            .as_mut()
            .filter(|session| session.life.is_active() && session.life.open.get())
            .and_then(|session| session.ui.as_mut())
            .map(action)
            .transpose()
    })
}

extern "system" fn session(mut env: JNIEnv<'_>, _: JClass<'_>) -> jlong {
    bridge::call(&mut env, |_| {
        Ok(with_window(|ui| Ok(ui.text_input_session()))?
            .flatten()
            .unwrap_or(0) as jlong)
    })
}

extern "system" fn hit(mut env: JNIEnv<'_>, _: JClass<'_>, x: jfloat, y: jfloat) -> jboolean {
    bridge::call(&mut env, |_| {
        Ok(SESSION
            .with_borrow(|session| {
                session.as_ref().is_some_and(|session| {
                    session.life.is_active()
                        && session.ui.as_ref().is_some_and(|ui| {
                            let scale = session.scale.0 as f32;
                            ui.focused_text_input_hit(Origin {
                                x: solor::px(x / scale),
                                y: solor::px(y / scale),
                            })
                        })
                })
            })
            .into())
    })
}

extern "system" fn readonly_selection_session(mut env: JNIEnv<'_>, _: JClass<'_>) -> jlong {
    bridge::call(&mut env, |_| {
        Ok(with_window(|ui| Ok(ui.readonly_text_selection_session()))?
            .flatten()
            .unwrap_or(0) as jlong)
    })
}

extern "system" fn readonly_selection_hit(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    x: jfloat,
    y: jfloat,
) -> jboolean {
    bridge::call(&mut env, |_| {
        Ok(SESSION
            .with_borrow(|session| {
                session.as_ref().is_some_and(|session| {
                    session.life.is_active()
                        && session.ui.as_ref().is_some_and(|ui| {
                            let scale = session.scale.0 as f32;
                            ui.focused_readonly_text_hit(Origin {
                                x: solor::px(x / scale),
                                y: solor::px(y / scale),
                            })
                        })
                })
            })
            .into())
    })
}

extern "system" fn selection(mut env: JNIEnv<'_>, _: JClass<'_>, token: jlong) -> jintArray {
    bridge::call(&mut env, |env| {
        let value = with_window(|ui| {
            let Some(state) = ui.text_input_state(token as u64)? else {
                return Ok(None);
            };
            let editor = ime_edit::Editor::new(state);
            let [anchor, head] = editor.selection();
            let [start, end] = if let Some([start, end]) = editor.composition() {
                [jint::try_from(start)?, jint::try_from(end)?]
            } else {
                [-1, -1]
            };
            Ok(Some([
                jint::try_from(anchor)?,
                jint::try_from(head)?,
                start,
                end,
            ]))
        })?
        .flatten();
        let Some(value) = value else {
            return Ok(ptr::null_mut());
        };
        let array = env.new_int_array(4)?;
        env.set_int_array_region(&array, 0, &value)?;
        Ok(array.into_raw())
    })
}

extern "system" fn editor_info(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    token: jlong,
    include_text: jboolean,
) -> jobject {
    bridge::call(&mut env, |env| {
        let object = with_window(|ui| {
            let action = ui
                .text_input_action(token as u64)
                .map_or(0, editor_action_code);
            let mode = ui.text_input_mode();
            let (purpose, decimal, signed) = if mode == TextInputMode::Password {
                (5, false, false)
            } else {
                match ui.text_input_purpose() {
                    TextInputPurpose::Text => (0, false, false),
                    TextInputPurpose::Email => (1, false, false),
                    TextInputPurpose::Url => (2, false, false),
                    TextInputPurpose::Phone => (3, false, false),
                    TextInputPurpose::Number { decimal, signed } => (4, decimal, signed),
                }
            };
            let multiline = mode == TextInputMode::Multiline;
            let Some(state) = ui.text_input_state(token as u64)? else {
                return Ok(JObject::null());
            };
            let allow_text = include_text != JNI_FALSE && mode != TextInputMode::Password;
            let ([anchor, head], surrounding) =
                ime_edit::Editor::new(state).initial_context(allow_text);
            let (text, offset) = if let Some((text, offset)) = surrounding {
                (
                    JObject::from(env.new_string(text)?),
                    jint::try_from(offset)?,
                )
            } else {
                (JObject::null(), 0)
            };
            Ok(env.new_object(
                "dev/solor/android/AndroidImeEditor",
                "(IIIIZZZLjava/lang/String;IJ)V",
                &[
                    JValue::Int(jint::try_from(anchor)?),
                    JValue::Int(jint::try_from(head)?),
                    JValue::Int(purpose),
                    JValue::Int(action),
                    JValue::Bool(decimal.into()),
                    JValue::Bool(signed.into()),
                    JValue::Bool(multiline.into()),
                    JValue::Object(&text),
                    JValue::Int(offset),
                    JValue::Long(state.text_revision().get() as jlong),
                ],
            )?)
        })?;
        Ok(object.map_or(ptr::null_mut(), JObject::into_raw))
    })
}

extern "system" fn text_revision(mut env: JNIEnv<'_>, _: JClass<'_>, token: jlong) -> jlong {
    bridge::call(&mut env, |_| {
        Ok(with_window(|ui| {
            Ok(ui
                .text_input_state(token as u64)?
                .map_or(0, |state| state.text_revision().get() as jlong))
        })?
        .unwrap_or(0))
    })
}

fn editor_action_code(action: TextInputAction) -> jint {
    match action {
        TextInputAction::Done => 1,
        TextInputAction::Go => 2,
        TextInputAction::Search => 3,
        TextInputAction::Send => 4,
        TextInputAction::Next => 5,
        TextInputAction::Previous => 6,
    }
}

extern "system" fn perform_editor_action(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    token: jlong,
    code: jint,
) -> jboolean {
    bridge::call(&mut env, |_| {
        let token = token as u64;
        let handled = with_window(|ui| {
            let Some(action) = ui
                .text_input_action(token)
                .filter(|action| editor_action_code(*action) == code)
            else {
                return Ok(false);
            };
            ui.dispatch_text_input_action(token, action)
        })?;
        Ok(handled.unwrap_or(false).into())
    })
}

extern "system" fn anchor(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    token: jlong,
    insertion: jboolean,
    editor: jboolean,
) -> jobject {
    bridge::call(&mut env, |env| {
        SESSION.with_borrow_mut(|session| {
            let Some(session) = session.as_mut().filter(|session| {
                session.ime_geometry_ready && session.life.is_active() && session.life.open.get()
            }) else {
                return Ok(ptr::null_mut());
            };
            let Some(ui) = session.ui.as_mut() else {
                return Ok(ptr::null_mut());
            };
            let token = token as u64;
            let caret = (insertion != JNI_FALSE)
                .then(|| ui.caret_bounds())
                .flatten();
            let bounds = (editor != JNI_FALSE)
                .then(|| ui.text_input_bounds(token))
                .flatten();
            let Some(state) = ui.text_input_state(token)? else {
                return Ok(ptr::null_mut());
            };
            let editor = ime_edit::Editor::new(state);
            let [anchor, head] = editor.selection();
            let (start, composing) = match (editor.composition(), state.preedit()) {
                (Some([start, _]), Some(preedit)) => {
                    (jint::try_from(start)?, env.new_string(&preedit.text)?)
                }
                _ => (-1, JString::default()),
            };
            let scale = session.scale.0 as f32;
            let caret = caret
                .map(|caret| view_rect(env, caret.origin, caret.size, scale))
                .transpose()?
                .unwrap_or_default();
            let bounds = bounds
                .map(|bounds| view_rect(env, bounds.origin, bounds.size, scale))
                .transpose()?
                .unwrap_or_default();
            let object = env.new_object(
                "dev/solor/android/AndroidImeAnchor",
                "(IIILjava/lang/String;[F[F)V",
                &[
                    JValue::Int(jint::try_from(anchor)?),
                    JValue::Int(jint::try_from(head)?),
                    JValue::Int(start),
                    JValue::Object(&composing),
                    JValue::Object(&caret),
                    JValue::Object(&bounds),
                ],
            )?;
            Ok(object.into_raw())
        })
    })
}

fn view_rect<'local>(
    env: &JNIEnv<'local>,
    origin: Origin,
    size: Size,
    scale: f32,
) -> Result<JFloatArray<'local>> {
    let x = origin.x.get();
    let y = origin.y.get();
    let rect = [x, y, x + size.width.get(), y + size.height.get()];
    let array = env.new_float_array(4)?;
    env.set_float_array_region(&array, 0, &rect.map(|edge| edge * scale))?;
    Ok(array)
}

extern "system" fn handles(mut env: JNIEnv<'_>, _: JClass<'_>, token: jlong) -> jobject {
    bridge::call(&mut env, |env| {
        SESSION.with_borrow_mut(|session| {
            let Some(session) = session.as_mut().filter(|session| {
                session.ime_geometry_ready && session.life.is_active() && session.life.open.get()
            }) else {
                return Ok(ptr::null_mut());
            };
            let Some(ui) = session.ui.as_mut() else {
                return Ok(ptr::null_mut());
            };
            let token = token as u64;
            let scale = session.scale.0 as f32;
            let (direction, read_only, has_text, all_selected, scroll, anchor, head, editor) =
                if let Some(state) = ui.text_input_state(token)? {
                    let selection = state.selection();
                    let has_text = !state.text().is_empty();
                    let all_selected = has_text && selection.range().len() == state.text().len();
                    let direction = match selection.anchor.cmp(&selection.head) {
                        std::cmp::Ordering::Less => 1,
                        std::cmp::Ordering::Equal => 0,
                        std::cmp::Ordering::Greater => -1,
                    };
                    let preedit = state.preedit().is_some();
                    let geometry = ui.text_input_selection_bounds(token).unwrap_or_default();
                    let scroll = ui.text_input_scroll_bounds(token);
                    let editor = scroll
                        .map(|scroll| scroll.bounds)
                        .or_else(|| ui.text_input_bounds(token));
                    let (anchor, head, editor) = if preedit {
                        Default::default()
                    } else {
                        (
                            geometry
                                .anchor
                                .filter(|_| direction != 0)
                                .map(|bounds| view_rect(env, bounds.origin, bounds.size, scale))
                                .transpose()?
                                .unwrap_or_default(),
                            geometry
                                .head
                                .map(|bounds| view_rect(env, bounds.origin, bounds.size, scale))
                                .transpose()?
                                .unwrap_or_default(),
                            editor
                                .map(|bounds| view_rect(env, bounds.origin, bounds.size, scale))
                                .transpose()?
                                .unwrap_or_default(),
                        )
                    };
                    (
                        direction,
                        false,
                        has_text,
                        all_selected,
                        scroll,
                        anchor,
                        head,
                        editor,
                    )
                } else if let Some(ro) = ui.readonly_text_selection_state(token) {
                    let geometry = ui.readonly_text_selection_bounds(token).unwrap_or_default();
                    let scroll = ui.readonly_text_scroll_bounds(token);
                    let editor = scroll
                        .map(|scroll| scroll.bounds)
                        .or_else(|| ui.readonly_text_bounds(token));
                    let direction = jint::from(ro.direction);
                    let (anchor, head, editor) = (
                        geometry
                            .anchor
                            .filter(|_| direction != 0)
                            .map(|bounds| view_rect(env, bounds.origin, bounds.size, scale))
                            .transpose()?
                            .unwrap_or_default(),
                        geometry
                            .head
                            .filter(|_| direction != 0)
                            .map(|bounds| view_rect(env, bounds.origin, bounds.size, scale))
                            .transpose()?
                            .unwrap_or_default(),
                        editor
                            .map(|bounds| view_rect(env, bounds.origin, bounds.size, scale))
                            .transpose()?
                            .unwrap_or_default(),
                    );
                    (
                        direction,
                        true,
                        ro.has_text,
                        ro.all_selected,
                        scroll,
                        anchor,
                        head,
                        editor,
                    )
                } else {
                    return Ok(ptr::null_mut());
                };
            Ok(env
                .new_object(
                    "dev/solor/android/AndroidTextHandles",
                    "(IZZZZZZZ[F[F[F)V",
                    &[
                        JValue::Int(direction),
                        JValue::Bool(read_only.into()),
                        JValue::Bool(has_text.into()),
                        JValue::Bool(all_selected.into()),
                        JValue::Bool(scroll.is_some_and(|bounds| bounds.left).into()),
                        JValue::Bool(scroll.is_some_and(|bounds| bounds.right).into()),
                        JValue::Bool(scroll.is_some_and(|bounds| bounds.above).into()),
                        JValue::Bool(scroll.is_some_and(|bounds| bounds.below).into()),
                        JValue::Object(&anchor),
                        JValue::Object(&head),
                        JValue::Object(&editor),
                    ],
                )?
                .into_raw())
        })
    })
}

extern "system" fn scroll(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    token: jlong,
    x: jfloat,
    y: jfloat,
) -> jboolean {
    bridge::call(&mut env, |_| {
        SESSION.with_borrow_mut(|session| {
            let Some(session) = session.as_mut().filter(|session| {
                session.ime_geometry_ready && session.life.is_active() && session.life.open.get()
            }) else {
                return Ok(JNI_FALSE);
            };
            let Some(ui) = session.ui.as_mut() else {
                return Ok(JNI_FALSE);
            };
            let token = token as u64;
            let scale = session.scale.0 as f32;
            let delta = ScrollDelta {
                x: solor::px(x / scale),
                y: solor::px(y / scale),
            };
            if let Some(state) = ui.text_input_state(token)? {
                if state.preedit().is_some() {
                    return Ok(JNI_FALSE);
                }
                return Ok(ui.scroll_text_input(token, delta)?.into());
            }
            if ui.readonly_text_selection_session() == Some(token) {
                return Ok(ui.scroll_readonly_text(token, delta)?.into());
            }
            Ok(JNI_FALSE)
        })
    })
}

extern "system" fn select_at(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    token: jlong,
    x: jfloat,
    y: jfloat,
    operation: jint,
) -> jboolean {
    bridge::call(&mut env, |_| {
        let mode = match operation {
            0 => TouchSelection::Word,
            1 => TouchSelection::Insertion,
            2 => TouchSelection::Anchor,
            3 => TouchSelection::Head,
            _ => return Ok(JNI_FALSE),
        };
        if !x.is_finite() || !y.is_finite() {
            return Ok(JNI_FALSE);
        }
        SESSION.with_borrow_mut(|session| {
            let Some(session) = session.as_mut().filter(|session| {
                session.life.is_active() && session.life.open.get() && session.surface.is_some()
            }) else {
                return Ok(JNI_FALSE);
            };
            let Some(ui) = session.ui.as_mut() else {
                return Ok(JNI_FALSE);
            };
            let scale = session.scale.0 as f32;
            let position = Origin {
                x: solor::px(x / scale),
                y: solor::px(y / scale),
            };
            let token = token as u64;
            let word = matches!(mode, TouchSelection::Word);
            let reveal_anchor = matches!(mode, TouchSelection::Anchor);
            if ui.readonly_text_selection_session() == Some(token) {
                let op = match mode {
                    TouchSelection::Word => ReadOnlySelectionOp::Word,
                    TouchSelection::Anchor => ReadOnlySelectionOp::Anchor,
                    TouchSelection::Head => ReadOnlySelectionOp::Head,
                    TouchSelection::Insertion => return Ok(JNI_FALSE),
                };
                if word && !ui.focused_readonly_text_hit(position) {
                    return Ok(JNI_FALSE);
                }
                return Ok(ui.readonly_text_select_at(token, position, op)?.into());
            }
            if word && !ui.focused_text_input_hit(position) {
                return Ok(JNI_FALSE);
            }
            let offset = ui.text_input_offset(token, position);
            let Some(state) = ui.text_input_state(token)? else {
                return Ok(JNI_FALSE);
            };
            let Some(offset) = offset.or_else(|| (word && state.text().is_empty()).then_some(0))
            else {
                return Ok(JNI_FALSE);
            };
            let Some(selection) = mode.at(state, offset) else {
                return Ok(JNI_FALSE);
            };
            if state.selection() == selection {
                return Ok(word.into());
            }
            Ok(ui
                .edit_text_input(token, |state| {
                    if reveal_anchor {
                        state.select_revealing_anchor(selection)?;
                    } else {
                        state.select(selection)?;
                    }
                    Ok(true)
                })?
                .into())
        })
    })
}

extern "system" fn text_action(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    token: jlong,
    operation: jint,
) -> jboolean {
    bridge::call(&mut env, |_| {
        let token = token as u64;
        let handled = with_window(|ui| {
            if ui.readonly_text_selection_session() == Some(token) {
                return match operation {
                    0 => ui.readonly_text_select_all(token),
                    1 => {
                        let Some(selected) = ui.readonly_text_selected_text(token) else {
                            return Ok(false);
                        };
                        ui.clipboard().write_text(selected)?;
                        Ok(true)
                    }
                    4 => ui.readonly_text_clear_selection(token),
                    _ => Ok(false),
                };
            }
            let action = match operation {
                0 => TextAction::SelectAll,
                1 => TextAction::Copy,
                2 => TextAction::Cut,
                3 => TextAction::Paste,
                _ => return Ok(false),
            };
            let clipboard = ui.clipboard();
            let Some(state) = ui.text_input_state(token)? else {
                return Ok(false);
            };
            match action.prepare(state, &clipboard)? {
                Some(TextActionEdit::ClipboardOnly) => Ok(true),
                Some(edit) => ui.edit_text_input(token, |state| edit.apply(state)),
                None => Ok(false),
            }
        })?;
        Ok(handled.unwrap_or(false).into())
    })
}

extern "system" fn context(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    token: jlong,
    before: jint,
    after: jint,
) -> jobject {
    bridge::call(&mut env, |env| {
        let (Ok(before), Ok(after)) = (usize::try_from(before), usize::try_from(after)) else {
            return Ok(ptr::null_mut());
        };
        let object = with_window(|ui| {
            let Some(state) = ui.text_input_state(token as u64)? else {
                return Ok(JObject::null());
            };
            let editor = ime_edit::Editor::new(state);
            let (text, [anchor, head], offset) = editor.surrounding(before, after);
            let text = env.new_string(text)?;
            Ok(env.new_object(
                "dev/solor/android/AndroidImeContext",
                "(Ljava/lang/String;III)V",
                &[
                    JValue::Object(&text),
                    JValue::Int(jint::try_from(anchor)?),
                    JValue::Int(jint::try_from(head)?),
                    JValue::Int(jint::try_from(offset)?),
                ],
            )?)
        })?;
        Ok(object.map_or(ptr::null_mut(), JObject::into_raw))
    })
}

extern "system" fn edit(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    token: jlong,
    expected: jlong,
    operation: jint,
    text: JString<'_>,
    a: jint,
    b: jint,
) -> jlong {
    bridge::call(&mut env, |env| {
        edit_window(token, expected, |state| {
            match operation {
                0 | 1 if !text.is_null() => {
                    ime_edit::replace(state, env.get_string(&text)?.into(), a, operation == 1)?
                }
                2 => state.finish_preedit()?,
                3..=6 if a >= 0 && b >= 0 => {
                    let (a, b) = (a as usize, b as usize);
                    match operation {
                        3 => return ime_edit::select(state, a, b),
                        4 => return ime_edit::mark_region(state, a, b),
                        _ => ime_edit::delete(state, a, b, operation == 6)?,
                    }
                }
                _ => return Ok(false),
            }
            Ok(true)
        })
    })
}

extern "system" fn replace_text(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    token: jlong,
    expected: jlong,
    start: jint,
    end: jint,
    text: JString<'_>,
    cursor: jint,
) -> jlong {
    bridge::call(&mut env, |env| {
        let (Ok(start), Ok(end)) = (usize::try_from(start), usize::try_from(end)) else {
            return Ok(0);
        };
        edit_window(token, expected, |state| {
            ime_edit::replace_range(state, start, end, env.get_string(&text)?.into(), cursor)
        })
    })
}

fn edit_window(
    token: jlong,
    expected: jlong,
    edit: impl FnOnce(&mut TextInputState) -> Result<bool>,
) -> Result<jlong> {
    let mut revision = None;
    with_window(|ui| {
        ui.edit_text_input(token as u64, |state| {
            revision = ime_edit::edit_at_revision(state, NonZeroU64::new(expected as u64), edit)?;
            Ok(revision.is_some())
        })
    })?;
    Ok(revision.map_or(0, |revision| revision.get() as jlong))
}
