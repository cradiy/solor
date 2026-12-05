use super::AndroidWindow;
use crate::{
    SESSION,
    accessibility_model::{AndroidAccessibilityState, AndroidNode},
    bridge,
};
use anyhow::Result;
use jni::{
    JNIEnv, NativeMethod,
    objects::{JClass, JObject, JString, JValue},
    sys::{JNI_FALSE, jboolean, jdouble, jfloat, jint, jintArray, jobject},
};
use solor::platform::WindowHandler;
use std::{ffi::c_void, ptr};

pub(crate) struct Accessibility {
    enabled: bool,
    state: AndroidAccessibilityState,
    pending_events: Vec<(i32, i32)>,
}

impl Default for Accessibility {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Accessibility {
    pub(crate) fn new(title: Option<String>) -> Self {
        Self {
            enabled: false,
            state: AndroidAccessibilityState::new(title),
            pending_events: Vec::new(),
        }
    }

    pub(crate) fn set_title(&mut self, title: Option<String>, density: f32) {
        let events = self.state.set_title(title, density);
        if self.enabled {
            self.pending_events.extend(events);
        }
    }

    pub(crate) fn set_enabled(
        &mut self,
        ui: &mut AndroidWindow,
        density: f32,
        enabled: bool,
    ) -> Result<()> {
        if self.enabled == enabled {
            return Ok(());
        }
        self.enabled = enabled;
        self.pending_events.clear();
        ui.set_semantics_enabled(enabled)?;
        if enabled {
            if let Some(tree) = ui.semantic_tree()? {
                let events = self.state.apply_initial(tree, density);
                self.pending_events.extend(events);
            }
        } else {
            self.state.clear();
        }
        Ok(())
    }

    pub(crate) fn sync(&mut self, ui: &mut AndroidWindow, density: f32) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        if let Some(update) = ui.take_semantic_updates()? {
            let events = self.state.apply_update(update, density);
            self.pending_events.extend(events);
        }
        Ok(())
    }

    fn drain_events(&mut self) -> Vec<i32> {
        let mut packed = Vec::with_capacity(self.pending_events.len() * 2);
        for (kind, vid) in self.pending_events.drain(..) {
            packed.push(kind);
            packed.push(vid);
        }
        packed
    }
}

pub(super) fn methods() -> [NativeMethod; 7] {
    [
        bridge::method("a11ySetEnabled", "(Z)V", set_enabled as *mut c_void),
        bridge::method("a11yRootId", "()I", root_id as *mut c_void),
        bridge::method(
            "a11yNode",
            "(I)Ldev/solor/android/AndroidA11yNode;",
            node as *mut c_void,
        ),
        bridge::method("a11yFocusedId", "()I", focused_id as *mut c_void),
        bridge::method("a11yHitTest", "(FF)I", hit_test as *mut c_void),
        bridge::method(
            "a11yPerformAction",
            "(IILjava/lang/String;DII)Z",
            perform_action as *mut c_void,
        ),
        bridge::method("a11yDrainEvents", "()[I", drain_events as *mut c_void),
    ]
}

extern "system" fn set_enabled(mut env: JNIEnv<'_>, _: JClass<'_>, enabled: jboolean) {
    bridge::call(&mut env, |_| {
        SESSION.with_borrow_mut(|session| {
            let Some(session) = session.as_mut() else {
                return Ok(());
            };
            if let Some(title) = session.life.pending_a11y_title.borrow_mut().take() {
                session
                    .accessibility
                    .set_title(Some(title), session.scale.0 as f32);
            }
            if let Some(ui) = &mut session.ui {
                session.accessibility.set_enabled(
                    ui,
                    session.scale.0 as f32,
                    enabled != JNI_FALSE,
                )?;
            }
            Ok(())
        })
    });
}

extern "system" fn root_id(mut env: JNIEnv<'_>, _: JClass<'_>) -> jint {
    bridge::call(&mut env, |_| {
        Ok(SESSION.with_borrow(|session| {
            session
                .as_ref()
                .filter(|s| s.accessibility.enabled && s.life.open.get())
                .map_or(-1, |s| s.accessibility.state.root_id())
        }))
    })
}

extern "system" fn focused_id(mut env: JNIEnv<'_>, _: JClass<'_>) -> jint {
    bridge::call(&mut env, |_| {
        Ok(SESSION.with_borrow(|session| {
            session
                .as_ref()
                .filter(|s| s.accessibility.enabled && s.life.open.get())
                .map_or(-1, |s| s.accessibility.state.focused_id())
        }))
    })
}

extern "system" fn hit_test(mut env: JNIEnv<'_>, _: JClass<'_>, x: jfloat, y: jfloat) -> jint {
    bridge::call(&mut env, |_| {
        Ok(SESSION.with_borrow(|session| {
            session
                .as_ref()
                .filter(|s| s.accessibility.enabled && s.life.open.get())
                .map_or(-1, |s| s.accessibility.state.hit_test(x, y))
        }))
    })
}

extern "system" fn node(mut env: JNIEnv<'_>, _: JClass<'_>, virtual_id: jint) -> jobject {
    bridge::call(&mut env, |env| {
        let cloned: Option<AndroidNode> = SESSION.with_borrow(|session| {
            session
                .as_ref()
                .filter(|s| s.accessibility.enabled && s.life.open.get())
                .and_then(|s| s.accessibility.state.node(virtual_id).cloned())
        });
        let Some(node) = cloned else {
            return Ok(ptr::null_mut());
        };
        let obj = build_java_node(env, &node)?;
        Ok(obj.into_raw())
    })
}

extern "system" fn perform_action(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    virtual_id: jint,
    action: jint,
    text: JString<'_>,
    num: jdouble,
    arg1: jint,
    arg2: jint,
) -> jboolean {
    bridge::call(&mut env, |env| {
        let text = if text.is_null() {
            None
        } else {
            Some(String::from(env.get_string(&text)?))
        };
        SESSION.with_borrow_mut(|session| {
            let Some(session) = session
                .as_mut()
                .filter(|s| s.accessibility.enabled && s.life.open.get())
            else {
                return Ok(JNI_FALSE);
            };
            let Some(ui) = &mut session.ui else {
                return Ok(JNI_FALSE);
            };
            let Some((target, sem_action)) = session.accessibility.state.decode_action(
                virtual_id,
                action,
                text.as_deref(),
                num,
                arg1,
                arg2,
            ) else {
                return Ok(JNI_FALSE);
            };
            let handled = ui.dispatch_semantic_action(target, sem_action)?;
            if handled {
                session.accessibility.sync(ui, session.scale.0 as f32)?;
                session.life.wake.request();
            }
            Ok(handled.into())
        })
    })
}

extern "system" fn drain_events(mut env: JNIEnv<'_>, _: JClass<'_>) -> jintArray {
    bridge::call(&mut env, |env| {
        let packed = SESSION.with_borrow_mut(|session| {
            session
                .as_mut()
                .map_or_else(Vec::new, |s| s.accessibility.drain_events())
        });
        let arr = env.new_int_array(i32::try_from(packed.len())?)?;
        if !packed.is_empty() {
            env.set_int_array_region(&arr, 0, &packed)?;
        }
        Ok(arr.into_raw())
    })
}

fn optional_jstring<'local>(
    env: &mut JNIEnv<'local>,
    value: Option<&str>,
) -> Result<JObject<'local>> {
    Ok(match value {
        Some(text) => JObject::from(env.new_string(text)?),
        None => JObject::null(),
    })
}

fn build_java_node<'local>(
    env: &mut JNIEnv<'local>,
    node: &AndroidNode,
) -> Result<JObject<'local>> {
    let children = env.new_int_array(i32::try_from(node.children.len())?)?;
    if !node.children.is_empty() {
        env.set_int_array_region(&children, 0, &node.children)?;
    }
    let bounds = env.new_int_array(4)?;
    env.set_int_array_region(&bounds, 0, &node.bounds_px)?;
    let extras = env.new_int_array(7)?;
    env.set_int_array_region(&extras, 0, &node.extras)?;

    let range = match node.range {
        Some(values) => {
            let arr = env.new_float_array(3)?;
            env.set_float_array_region(&arr, 0, &values)?;
            JObject::from(arr)
        }
        None => JObject::null(),
    };

    let class_name = JObject::from(env.new_string(node.class_name)?);
    let text = optional_jstring(env, node.text.as_deref())?;
    let content_desc = optional_jstring(env, node.content_description.as_deref())?;
    let hint = optional_jstring(env, node.hint_text.as_deref())?;
    let state_desc = optional_jstring(env, node.state_description.as_deref())?;
    let resource_id = optional_jstring(env, node.view_id_resource_name.as_deref())?;

    let children_obj = JObject::from(children);
    let bounds_obj = JObject::from(bounds);
    let extras_obj = JObject::from(extras);

    Ok(env.new_object(
        "dev/solor/android/AndroidA11yNode",
        "(II[ILjava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;[II[I[F)V",
        &[
            JValue::Int(node.virtual_id),
            JValue::Int(node.parent_id),
            JValue::Object(&children_obj),
            JValue::Object(&class_name),
            JValue::Object(&text),
            JValue::Object(&content_desc),
            JValue::Object(&hint),
            JValue::Object(&state_desc),
            JValue::Object(&resource_id),
            JValue::Object(&bounds_obj),
            JValue::Int(node.flags),
            JValue::Object(&extras_obj),
            JValue::Object(&range),
        ],
    )?)
}
