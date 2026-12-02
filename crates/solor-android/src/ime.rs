use crate::{SESSION, bridge, ime_edit};
use anyhow::Result;
use jni::{
    JNIEnv, NativeMethod,
    objects::{JClass, JFloatArray, JObject, JString, JValue},
    sys::{JNI_FALSE, jboolean, jfloat, jint, jintArray, jlong, jobject},
};
use solor::{
    layout::{Origin, Size},
    platform::WindowHandler,
};
use solor_render_cpu::CpuWindow;
use std::{ffi::c_void, ptr};

pub(super) fn methods() -> [NativeMethod; 6] {
    [
        bridge::method("imeSession", "()J", session as *mut c_void),
        bridge::method("imeHit", "(FF)Z", hit as *mut c_void),
        bridge::method("imeSelection", "(J)[I", selection as *mut c_void),
        bridge::method(
            "imeAnchor",
            "(JZZ)Ldev/solor/android/AndroidImeAnchor;",
            anchor as *mut c_void,
        ),
        bridge::method(
            "imeContext",
            "(JII)Ldev/solor/android/AndroidImeContext;",
            context as *mut c_void,
        ),
        bridge::method("imeEdit", "(JILjava/lang/String;II)Z", edit as *mut c_void),
    ]
}

fn with_window<T>(action: impl FnOnce(&mut CpuWindow) -> Result<T>) -> Result<Option<T>> {
    SESSION.with_borrow_mut(|session| {
        session
            .as_mut()
            .filter(|session| session.life.active.get() && session.life.open.get())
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
                    session.life.active.get()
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
                session.ime_geometry_ready && session.life.active.get() && session.life.open.get()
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
    operation: jint,
    text: JString<'_>,
    a: jint,
    b: jint,
) -> jboolean {
    bridge::call(&mut env, |env| {
        let accepted = with_window(|ui| {
            ui.edit_text_input(token as u64, |state| {
                match operation {
                    0 | 1 if !text.is_null() => {
                        ime_edit::replace(state, env.get_string(&text)?.into(), a, operation == 1)?
                    }
                    2 => ime_edit::finish(state)?,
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
        })?
        .unwrap_or(false);
        Ok(if accepted { 1 } else { JNI_FALSE })
    })
}
