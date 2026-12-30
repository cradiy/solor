pub use jni;

use super::{
    SESSION, Session, WindowLife,
    cursor::PointerIcon,
    documents, elapsed, file_drop, mouse, permissions, services,
    surface::Surface,
    window_state::{from_android_argb, from_android_insets},
};
use anyhow::{Context, Result, ensure};
use jni::{
    JNIEnv, JavaVM, NativeMethod,
    objects::{GlobalRef, JClass, JIntArray, JObject, JObjectArray, JString, JValue},
    sys::{JNI_FALSE, JNI_TRUE, jboolean, jfloat, jint, jlong},
};
use solor::{
    BackEdge, BackEvent,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::Origin,
    platform::{
        AppLifecycle, HapticFeedback, MemoryTrimLevel, ScreenOrientation, SystemBarAppearance,
        SystemBarStyle, WindowEvent, WindowHandler, WindowInsets, evdev::physical_key,
    },
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample, ScrollDelta},
    raster::RasterScale,
    style::Cursor,
};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    process::ExitCode,
    rc::Rc,
    sync::{Arc, OnceLock},
    task::{Wake, Waker},
};

static ENTRY: OnceLock<fn() -> ExitCode> = OnceLock::new();

pub(crate) struct WakeHost {
    vm: JavaVM,
    view: GlobalRef,
}

impl WakeHost {
    pub(super) fn with_view<T>(
        &self,
        operation: &'static str,
        action: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> Result<T>,
    ) -> Result<T> {
        let mut env = self.vm.get_env().context(operation)?;
        scoped_jni(&mut env, operation, |env| action(env, self.view.as_obj()))
    }

    pub(crate) fn request(&self) {
        self.post("wake");
    }

    fn post(&self, method: &'static str) {
        if let Ok(mut env) = self.vm.attach_current_thread() {
            let _ = env.call_method(self.view.as_obj(), method, "()V", &[]);
        }
    }

    pub(crate) fn title(&self, title: &str) -> jni::errors::Result<()> {
        let mut env = self.vm.get_env()?;
        let title = env.new_string(title)?;
        env.call_method(
            self.view.as_obj(),
            "updateTitle",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&title)],
        )?;
        Ok(())
    }

    pub(super) fn fullscreen(&self, enabled: bool) -> io::Result<()> {
        let accepted = self
            .with_view("setting Android fullscreen", |env, view| {
                Ok(env
                    .call_method(
                        view,
                        "setFullscreen",
                        "(Z)Z",
                        &[JValue::Bool(enabled.into())],
                    )?
                    .z()?)
            })
            .map_err(io::Error::other)?;
        if accepted {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Android immersive fullscreen is unavailable",
            ))
        }
    }

    pub(super) fn system_bar_appearance(&self, appearance: SystemBarAppearance) -> io::Result<()> {
        let encode = |style| match style {
            SystemBarStyle::Automatic => 0,
            SystemBarStyle::Light => 1,
            SystemBarStyle::Dark => 2,
        };
        let accepted = self
            .with_view("setting Android system bar appearance", |env, view| {
                Ok(env
                    .call_method(
                        view,
                        "setSystemBarAppearance",
                        "(II)Z",
                        &[
                            JValue::Int(encode(appearance.status)),
                            JValue::Int(encode(appearance.navigation)),
                        ],
                    )?
                    .z()?)
            })
            .map_err(io::Error::other)?;
        if accepted {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Android system bar appearance is unavailable",
            ))
        }
    }

    pub(super) fn screen_orientation(&self, orientation: ScreenOrientation) -> io::Result<()> {
        let code = match orientation {
            ScreenOrientation::Automatic => 0,
            ScreenOrientation::Portrait => 1,
            ScreenOrientation::Landscape => 2,
            ScreenOrientation::ReversePortrait => 3,
            ScreenOrientation::ReverseLandscape => 4,
            ScreenOrientation::Locked => 5,
        };
        let accepted = self
            .with_view("requesting Android screen orientation", |env, view| {
                Ok(env
                    .call_method(
                        view,
                        "requestScreenOrientation",
                        "(I)Z",
                        &[JValue::Int(code)],
                    )?
                    .z()?)
            })
            .map_err(io::Error::other)?;
        if accepted {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Android screen orientation is unavailable",
            ))
        }
    }

    pub(super) fn set_soft_keyboard_visible(&self, visible: bool) -> io::Result<()> {
        self.with_view("requesting Android keyboard visibility", |env, view| {
            env.call_method(
                view,
                "setSoftKeyboardVisible",
                "(Z)V",
                &[JValue::Bool(visible.into())],
            )?;
            Ok(())
        })
        .map_err(io::Error::other)
    }

    pub(super) fn scaled_font_size(&self, size: solor::Pixels) -> solor::Pixels {
        self.with_view("scaling Android font size", |env, view| {
            let value = env
                .call_method(view, "scaledFontSize", "(F)F", &[JValue::Float(size.get())])?
                .f()?;
            Ok(solor::px(value))
        })
        .unwrap_or_else(|error| {
            log::warn!("Android font scaling failed: {error:#}");
            size
        })
    }

    pub(super) fn use_application_insets(&self) -> io::Result<()> {
        let accepted = self
            .with_view("enabling Android edge-to-edge layout", |env, view| {
                Ok(env
                    .call_method(view, "useApplicationInsets", "()Z", &[])?
                    .z()?)
            })
            .map_err(io::Error::other)?;
        if accepted {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "application-managed insets require Android 11 or newer",
            ))
        }
    }

    pub(super) fn haptic_feedback(&self, feedback: HapticFeedback) -> Result<bool> {
        let code = match feedback {
            HapticFeedback::Selection => 0,
            HapticFeedback::Confirm => 1,
            HapticFeedback::Reject => 2,
            HapticFeedback::LongPress => 3,
            HapticFeedback::GestureStart => 4,
            HapticFeedback::GestureEnd => 5,
        };
        self.with_view("requesting Android haptic feedback", |env, view| {
            Ok(env
                .call_method(
                    view,
                    "performSolorHapticFeedback",
                    "(I)Z",
                    &[JValue::Int(code)],
                )?
                .z()?)
        })
    }

    fn sync_back(&self, env: &mut JNIEnv<'_>, current: &mut bool, active: bool) -> Result<()> {
        if *current != active {
            scoped_jni(env, "updating Android Back handling", |env| {
                env.call_method(
                    self.view.as_obj(),
                    "setBackEnabled",
                    "(Z)V",
                    &[JValue::Bool(active.into())],
                )?;
                Ok(())
            })?;
            *current = active;
        }
        Ok(())
    }

    fn sync_pointer_icon(
        &self,
        env: &mut JNIEnv<'_>,
        icon: &mut PointerIcon,
        cursor: Cursor,
    ) -> Result<()> {
        icon.sync(cursor, |icon| {
            // View updates the icon through a posted Android message.
            scoped_jni(env, "setting Android pointer icon", |env| {
                env.call_method(
                    self.view.as_obj(),
                    "updatePointerIcon",
                    "(I)V",
                    &[JValue::Int(icon)],
                )?;
                Ok(())
            })
        })
    }
}

impl Wake for WakeHost {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.post("wakeTasks");
    }
}

pub(super) fn scoped_jni<T>(
    env: &mut JNIEnv<'_>,
    operation: &'static str,
    action: impl FnOnce(&mut JNIEnv<'_>) -> Result<T>,
) -> Result<T> {
    let result = env.with_local_frame(16, |env| {
        let result = action(env);
        if !env.exception_check()? {
            return result;
        }
        let exception = env.exception_occurred()?;
        env.exception_clear()?;
        let mut kind = std::io::ErrorKind::Other;
        for (class, candidate) in [
            (
                "java/lang/SecurityException",
                std::io::ErrorKind::PermissionDenied,
            ),
            (
                "java/io/FileNotFoundException",
                std::io::ErrorKind::NotFound,
            ),
            (
                "java/lang/UnsupportedOperationException",
                std::io::ErrorKind::Unsupported,
            ),
            (
                "java/lang/IllegalArgumentException",
                std::io::ErrorKind::InvalidInput,
            ),
        ] {
            if env.is_instance_of(&exception, class)? {
                kind = candidate;
                break;
            }
        }
        Err(std::io::Error::new(kind, "Android rejected the request").into())
    });
    if env.exception_check()? {
        env.exception_clear()?;
    }
    result.context(operation)
}

/// Registers the Android host entry and JNI callbacks on library load.
pub fn initialize(vm: JavaVM, entry: fn() -> ExitCode) -> Result<()> {
    let mut env = vm.get_env()?;
    let mut methods = Vec::from([
        method(
            "attach",
            "(Ldev/solor/android/SolorView;Landroid/view/Surface;IIF[IZ)V",
            attach as *mut c_void,
        ),
        method("detachSurface", "()V", detach_surface as *mut c_void),
        method(
            "saveInstanceState",
            "(Landroid/os/Bundle;)V",
            super::saved_state::save as *mut c_void,
        ),
        method("destroy", "()V", destroy as *mut c_void),
        method("active", "(Z)V", active as *mut c_void),
        method(
            "appForegroundChanged",
            "(Z)V",
            app_foreground_changed as *mut c_void,
        ),
        method("trimIdle", "()V", trim_idle as *mut c_void),
        method("trimMemory", "(I)V", trim_memory as *mut c_void),
        method(
            "thermalStatusChanged",
            "(I)V",
            thermal_status_changed as *mut c_void,
        ),
        method("hasNativeVideo", "()Z", has_native_video as *mut c_void),
        method("hasNotifications", "()Z", has_notifications as *mut c_void),
        method("hasSharing", "()Z", has_sharing as *mut c_void),
        method(
            "receiveUrl",
            "(Ljava/lang/String;)V",
            super::url_requests::receive_url as *mut c_void,
        ),
        method(
            "animationScaleChanged",
            "(F)V",
            animation_scale_changed as *mut c_void,
        ),
        method("fontScaleChanged", "()V", font_scale_changed as *mut c_void),
        method(
            "colorSchemeChanged",
            "(I)V",
            color_scheme_changed as *mut c_void,
        ),
        method(
            "accentColorChanged",
            "(I)V",
            accent_color_changed as *mut c_void,
        ),
        method(
            "windowInsetsChanged",
            "(F[I)V",
            window_insets_changed as *mut c_void,
        ),
        method(
            "fullscreenChanged",
            "(Z)V",
            fullscreen_changed as *mut c_void,
        ),
        method("poll", "()I", poll as *mut c_void),
        method("draw", "(J)J", draw as *mut c_void),
        method("touch", "(IIFFJ)V", touch as *mut c_void),
        method("mouse", "(IIIIFFFF)V", mouse as *mut c_void),
        method("key", "(Ljava/lang/String;IIIZZ)Z", key as *mut c_void),
        method("back", "(IIF)Z", back as *mut c_void),
        method("fileDrag", "(ZFF)Z", file_drop::hover as *mut c_void),
        method(
            "dropFiles",
            "([Ldev/solor/android/AndroidDocument;)Z",
            file_drop::drop_files as *mut c_void,
        ),
        method(
            "filePickerResult",
            "(J[Ljava/lang/Object;Ljava/lang/String;)V",
            documents::complete as *mut c_void,
        ),
        method(
            "permissionResult",
            "(I[ILjava/lang/String;)V",
            permissions::complete as *mut c_void,
        ),
    ]);
    methods.extend(super::ime::methods());
    methods.extend(super::accessibility::methods());
    #[cfg(feature = "audio")]
    methods.extend(super::audio::methods());
    #[cfg(feature = "audio-routing")]
    methods.push(method(
        "audioOutputsChanged",
        "()V",
        super::audio_outputs::changed as *mut c_void,
    ));
    #[cfg(feature = "bluetooth-le")]
    methods.extend(super::bluetooth::methods());
    #[cfg(feature = "usb-host")]
    methods.extend(super::usb::methods());
    #[cfg(feature = "system-controls")]
    methods.push(super::media_notification::command_method());
    #[cfg(feature = "sharing")]
    methods.push(super::incoming_share::receive_method());
    #[cfg(feature = "notifications")]
    methods.push(method(
        "notificationReply",
        "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Z",
        super::notifications::reply as *mut c_void,
    ));
    #[cfg(feature = "notifications")]
    methods.push(method(
        "notificationEvent",
        "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)V",
        super::notifications::event as *mut c_void,
    ));
    env.register_native_methods("dev/solor/android/Bridge", &methods)
        .context("registering the Solor Android host")?;
    ENTRY
        .set(entry)
        .map_err(|_| anyhow::anyhow!("Solor Android entry already registered"))
}

extern "system" fn has_native_video(_: JNIEnv<'_>, _: JClass<'_>) -> jboolean {
    cfg!(feature = "video").into()
}

extern "system" fn has_notifications(_: JNIEnv<'_>, _: JClass<'_>) -> jboolean {
    cfg!(feature = "notifications").into()
}

extern "system" fn has_sharing(_: JNIEnv<'_>, _: JClass<'_>) -> jboolean {
    cfg!(feature = "sharing").into()
}

pub(super) fn method(name: &str, sig: &str, fn_ptr: *mut c_void) -> NativeMethod {
    NativeMethod {
        name: name.into(),
        sig: sig.into(),
        fn_ptr,
    }
}

pub(super) fn call<T: Default>(
    env: &mut JNIEnv<'_>,
    action: impl FnOnce(&mut JNIEnv<'_>) -> Result<T>,
) -> T {
    let error = match catch_unwind(AssertUnwindSafe(|| action(env))) {
        Ok(Ok(value)) => return value,
        Ok(Err(error)) => format!("{error:#}"),
        Err(_) => "Solor Android callback panicked".to_owned(),
    };
    if !env.exception_check().unwrap_or(true) {
        let _ = env.throw_new("java/lang/IllegalStateException", error);
    }
    T::default()
}

extern "system" fn attach(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    view: JObject<'_>,
    surface: JObject<'_>,
    width: jint,
    height: jint,
    density: jfloat,
    insets: JIntArray<'_>,
    foreground: jboolean,
) {
    call(&mut env, |env| {
        let insets = (!insets.is_null())
            .then(|| read_insets(env, &insets, density))
            .transpose()?;
        let surface = Surface::new(env, &surface)?;
        let opened = SESSION.with_borrow_mut(|current| {
            let first = current.is_none();
            if first {
                *current = Some(Session {
                    ui: None,
                    life: Rc::new(WindowLife {
                        schedule: Default::default(),
                        rendered: Cell::new(0),
                        submitted: Cell::new(0),
                        text_shaper: Default::default(),
                        #[cfg(feature = "gpu")]
                        gpu_hooks: Default::default(),
                        open: Cell::new(true),
                        state: Default::default(),
                        lifecycle: super::LifecycleState::new(lifecycle_phase(foreground)),
                        resources: Default::default(),
                        saved_state: Default::default(),
                        native_views: Default::default(),
                        #[cfg(feature = "audio-routing")]
                        audio_output_listeners: Default::default(),
                        #[cfg(feature = "bluetooth-le")]
                        bluetooth: Default::default(),
                        #[cfg(feature = "usb-host")]
                        usb: Default::default(),
                        close_guard: RefCell::default(),
                        pending_a11y_title: RefCell::default(),
                        #[cfg(feature = "sharing")]
                        shares: Default::default(),
                        urls: Default::default(),
                        #[cfg(feature = "notifications")]
                        notifications: Default::default(),
                        wake: Arc::new(WakeHost {
                            vm: env.get_java_vm()?,
                            view: env.new_global_ref(&view)?,
                        }),
                    }),
                    pending_surface: None,
                    ime_geometry_ready: false,
                    scale: RasterScale::ONE,
                    animation_origin: None,
                    mouse: Default::default(),
                    pointer_icon: Default::default(),
                    file_drop: Default::default(),
                    accessibility: Default::default(),
                    back_enabled: false,
                });
            }
            let session = current.as_mut().context("missing Android session")?;
            session.attach(surface, width, height, density)?;
            if let Some(insets) = insets {
                session.life.state.set_insets(insets);
            }
            Ok::<_, anyhow::Error>(first.then(|| session.life.clone()))
        })?;
        if let Some(life) = opened {
            let scale = env.call_method(&view, "animationScale", "()F", &[])?.f()?;
            life.state.set_animation_scale(scale);
            life.state.publish();
            let scheme = env
                .call_method(&view, "colorSchemePreference", "()I", &[])?
                .i()?;
            life.state.update_color_scheme(color_scheme(scheme));
            let accent = env
                .call_method(&view, "systemAccentColor", "()I", &[])?
                .i()?;
            life.state.update_accent_color(from_android_argb(accent));
            let thermal = env.call_method(&view, "thermalStatus", "()I", &[])?.i()?;
            life.resources.update_thermal(thermal);
            #[cfg(feature = "audio")]
            super::audio::bind(env, &view)?;
            services::bind(&life);
            documents::install_filesystem(env, &view)?;
            load_system_fonts(env, &view)?;
            let entry = ENTRY.get().context("missing Solor Android entry")?;
            let result = entry();
            let mounted = SESSION.with_borrow(|session| {
                session.as_ref().is_some_and(|session| session.ui.is_some())
            });
            ensure!(
                result == ExitCode::SUCCESS && mounted,
                "Solor Android entry did not mount a window"
            );
        }
        Ok(())
    });
}

fn lifecycle_phase(foreground: jboolean) -> AppLifecycle {
    if foreground == JNI_FALSE {
        AppLifecycle::Background
    } else {
        AppLifecycle::Foreground
    }
}

extern "system" fn app_foreground_changed(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    foreground: jboolean,
) {
    call(&mut env, |_| {
        // Activity callbacks run even when the host has stopped scheduling frames.
        // Keep session borrows out of listeners that call back into window services.
        if let Ok(life) = services::current_window() {
            let phase = lifecycle_phase(foreground);
            life.lifecycle.update(phase);
            if phase == AppLifecycle::Background {
                trim_caches(true);
            }
        }
        Ok(())
    });
}

extern "system" fn font_scale_changed(mut env: JNIEnv<'_>, _: JClass<'_>) {
    call(&mut env, |_| {
        SESSION.with_borrow_mut(|session| {
            if let Some(ui) = session.as_mut().and_then(|s| s.ui.as_mut()) {
                ui.context().refresh_font_scale()?;
            }
            Ok(())
        })
    });
}

extern "system" fn animation_scale_changed(mut env: JNIEnv<'_>, _: JClass<'_>, scale: jfloat) {
    call(&mut env, |_| {
        SESSION.with_borrow(|session| {
            if let Some(session) = session.as_ref().filter(|session| session.life.open.get()) {
                session.life.state.set_animation_scale(scale);
            }
        });
        Ok(())
    });
}

fn color_scheme(value: jint) -> Option<solor::platform::ColorScheme> {
    use solor::platform::ColorScheme;

    match value {
        1 => Some(ColorScheme::Light),
        2 => Some(ColorScheme::Dark),
        _ => None,
    }
}

extern "system" fn color_scheme_changed(mut env: JNIEnv<'_>, _: JClass<'_>, scheme: jint) {
    call(&mut env, |_| {
        if let Ok(life) = services::current_window() {
            life.state.update_color_scheme(color_scheme(scheme));
        }
        Ok(())
    });
}

extern "system" fn accent_color_changed(mut env: JNIEnv<'_>, _: JClass<'_>, argb: jint) {
    call(&mut env, |_| {
        if let Ok(life) = services::current_window() {
            life.state.update_accent_color(from_android_argb(argb));
        }
        Ok(())
    });
}

fn trim_caches(release_retained: bool) {
    SESSION.with_borrow_mut(|session| {
        if let Some(ui) = session.as_mut().and_then(|session| session.ui.as_mut()) {
            if release_retained {
                ui.trim_hidden();
            } else {
                ui.trim_idle();
            }
        }
    });
}

extern "system" fn trim_idle(mut env: JNIEnv<'_>, _: JClass<'_>) {
    call(&mut env, |_| {
        trim_caches(false);
        Ok(())
    });
}

extern "system" fn trim_memory(mut env: JNIEnv<'_>, _: JClass<'_>, level: jint) {
    call(&mut env, |_| {
        if let Ok(life) = services::current_window()
            && let Some(level) = life.resources.trim_memory(level)
        {
            match level {
                // onStop owns the hidden transition. A posted UI_HIDDEN can arrive after resume.
                MemoryTrimLevel::UiHidden => {}
                MemoryTrimLevel::Moderate => trim_caches(false),
                MemoryTrimLevel::Background | MemoryTrimLevel::Critical => trim_caches(true),
            }
        }
        Ok(())
    });
}

extern "system" fn thermal_status_changed(mut env: JNIEnv<'_>, _: JClass<'_>, status: jint) {
    call(&mut env, |_| {
        if let Ok(life) = services::current_window() {
            life.resources.update_thermal(status);
        }
        Ok(())
    });
}

fn read_insets(env: &JNIEnv<'_>, insets: &JIntArray<'_>, density: jfloat) -> Result<WindowInsets> {
    let mut values = [0; 12];
    env.get_int_array_region(insets, 0, &mut values)?;
    from_android_insets(values, density)
}

extern "system" fn window_insets_changed(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    density: jfloat,
    insets: JIntArray<'_>,
) {
    call(&mut env, |env| {
        SESSION.with_borrow(|session| {
            if let Some(session) = session.as_ref().filter(|session| session.life.open.get()) {
                session
                    .life
                    .state
                    .set_insets(read_insets(env, &insets, density)?);
            }
            Ok(())
        })
    });
}

fn load_system_fonts(env: &mut JNIEnv<'_>, view: &JObject<'_>) -> Result<()> {
    let paths = env.call_method(view, "systemFontFiles", "()[Ljava/lang/String;", &[])?;
    let paths = JObjectArray::from(paths.l()?);
    let mut files = Vec::new();
    for index in 0..env.get_array_length(&paths)? {
        let path = env.get_object_array_element(&paths, index)?;
        let path = env.auto_local(JString::from(path));
        let value = env.get_string(&path)?;
        files.push(PathBuf::from(String::from(value)));
    }

    let default = env
        .call_method(view, "systemDefaultFont", "()Lkotlin/Pair;", &[])?
        .l()?;
    let face = font_face(env, default)?;
    solor::text::Fonts::install_android_system_fonts(files, face, match_script_font);
    Ok(())
}

fn match_script_font(script: &str, locale: &str) -> Option<(PathBuf, u32)> {
    let window = services::current_window().ok()?;
    window
        .wake
        .with_view("matching Android script font", |env, view| {
            let script = env.new_string(script)?;
            let locale = env.new_string(locale)?;
            let face = env
                .call_method(
                    view,
                    "systemScriptFont",
                    "(Ljava/lang/String;Ljava/lang/String;)Lkotlin/Pair;",
                    &[JValue::Object(&script), JValue::Object(&locale)],
                )?
                .l()?;
            font_face(env, face)
        })
        .unwrap_or_else(|err| {
            log::warn!("Android font match failed for {script}: {err:#}");
            None
        })
}

fn font_face(env: &mut JNIEnv<'_>, pair: JObject<'_>) -> Result<Option<(PathBuf, u32)>> {
    if pair.is_null() {
        return Ok(None);
    }
    let file = env
        .call_method(&pair, "getFirst", "()Ljava/lang/Object;", &[])?
        .l()?;
    let path = PathBuf::from(String::from(env.get_string(&JString::from(file))?));
    let index = env
        .call_method(&pair, "getSecond", "()Ljava/lang/Object;", &[])?
        .l()?;
    let index = env.call_method(index, "intValue", "()I", &[])?.i()?;
    Ok(Some((path, u32::try_from(index)?)))
}

extern "system" fn detach_surface(_: JNIEnv<'_>, _: JClass<'_>) {
    SESSION.with_borrow_mut(|session| {
        if let Some(session) = session {
            session.detach_surface();
        }
    });
}

extern "system" fn destroy(mut env: JNIEnv<'_>, _: JClass<'_>) {
    call(&mut env, |_| {
        documents::close();
        permissions::close();
        #[cfg(feature = "audio")]
        super::audio::unbind();
        services::unbind();
        if let Some(session) = SESSION.with_borrow_mut(Option::take) {
            session.life.retire();
        }
        Ok(())
    })
}

extern "system" fn active(mut env: JNIEnv<'_>, _: JClass<'_>, active: jboolean) {
    call(&mut env, |env| {
        SESSION.with_borrow_mut(|session| {
            if let Some(session) = session
                && let Some(ui) = &mut session.ui
            {
                let active = active != JNI_FALSE;
                if session.life.open.get() && session.life.state.set_active(active) {
                    if !active && let Some(cancel) = session.mouse.cancel() {
                        ui.event(WindowEvent::Pointer(cancel))?;
                    }
                    ui.event(WindowEvent::KeyboardFocus(active))?;
                    ui.event(WindowEvent::StateChanged(session.life.state.get()))?;
                    if !active {
                        session.life.wake.sync_pointer_icon(
                            env,
                            &mut session.pointer_icon,
                            Cursor::Default,
                        )?;
                    }
                    session.life.wake.request();
                }
            }
            Ok(())
        })
    })
}

extern "system" fn fullscreen_changed(mut env: JNIEnv<'_>, _: JClass<'_>, fullscreen: jboolean) {
    call(&mut env, |_| {
        SESSION.with_borrow_mut(|session| {
            if let Some(session) = session
                && session.life.open.get()
                && let Some(ui) = &mut session.ui
                && session.life.state.set_fullscreen(fullscreen != JNI_FALSE)
            {
                ui.event(WindowEvent::StateChanged(session.life.state.get()))?;
            }
            Ok(())
        })
    });
}

extern "system" fn poll(mut env: JNIEnv<'_>, _: JClass<'_>) -> jint {
    const CLOSED: jint = 0;
    const IDLE: jint = 1;
    const REDRAW: jint = 2;
    call(&mut env, |_| {
        let life = SESSION.with_borrow(|session| session.as_ref().map(|s| s.life.clone()));
        // Listeners may call window services, so publish outside the session borrow.
        if let Some(life) = life
            && life.open.get()
        {
            life.state.publish();
        }
        SESSION.with_borrow_mut(|session| {
            let Some(session) = session else {
                return Ok(IDLE);
            };
            let mut redraw = false;
            if session.life.open.get()
                && let Some(ui) = &mut session.ui
            {
                let waker = Waker::from(session.life.wake.clone());
                #[cfg(feature = "gpu")]
                if let super::Backend::Gpu(presenter) = &mut ui.renderer_mut().backend {
                    redraw = presenter.recover()?;
                }
                session.file_drop.poll(ui, &waker, &session.life)?;
                if session.life.open.get() {
                    ui.poll_tasks(&waker)?;
                    // Semantic updates can flush pending bindings before the next draw.
                    redraw |= ui
                        .next_redraw()
                        .is_some_and(|at| at <= solor::Instant::now());
                    if let Some(title) = session.life.pending_a11y_title.borrow_mut().take() {
                        session
                            .accessibility
                            .set_title(Some(title), session.scale.0 as f32);
                    }
                    session.accessibility.sync(ui, session.scale.0 as f32)?;
                }
            }
            Ok(if !session.life.open.get() {
                CLOSED
            } else if redraw {
                REDRAW
            } else {
                IDLE
            })
        })
    })
}

fn animation_delay(schedule: &solor::platform::FrameSchedule) -> jlong {
    let Some(next) = schedule.next_tick() else {
        return 0;
    };
    let wait = next
        .saturating_duration_since(solor::Instant::now())
        .as_millis() as jlong;
    // Positive delays are UI timers, -1 is idle. Rate limits need a lead time for vsync.
    if wait > 1 { -wait } else { 0 }
}

extern "system" fn draw(mut env: JNIEnv<'_>, _: JClass<'_>, timestamp: jlong) -> jlong {
    call(&mut env, |env| {
        SESSION.with_borrow_mut(|session| {
            let Some(session) = session else {
                return Ok(-1);
            };
            let Some(ui) = &mut session.ui else {
                return Ok(-1);
            };
            if !ui.renderer().has_surface() {
                return Ok(-1);
            }
            if !session.life.open.get() {
                return Ok(-1);
            }
            let schedule = &session.life.schedule;
            let now = solor::Instant::now();
            // A sub-millisecond wakeup difference must not cost an entire refresh.
            let tick = match schedule.next_tick() {
                Some(next) if next > now && (next - now).as_millis() == 0 => next,
                _ => now,
            };
            if !schedule.accept_tick(tick) {
                return Ok(animation_delay(schedule));
            }
            session.ime_geometry_ready = false;
            ui.event(WindowEvent::FrameReady(elapsed(
                &mut session.animation_origin,
                timestamp,
            )))?;
            let viewport = session.life.state.viewport(ui.renderer().surface_size);
            let frame = ui.frame(viewport, session.scale)?;
            session.life.wake.sync_back(
                env,
                &mut session.back_enabled,
                ui.handles_back()? || session.life.close_guard.borrow().is_some(),
            )?;
            let animate = match frame {
                super::AndroidFrame::Ready { animate, submitted } => {
                    let life = &session.life;
                    life.rendered.set(life.rendered.get() + 1);
                    if submitted {
                        life.submitted.set(life.submitted.get() + 1);
                    }
                    ui.frame_submitted()?;
                    super::native_view::sync(life, ui, viewport, session.scale);
                    animate
                }
                super::AndroidFrame::Retry => return Ok(0),
                super::AndroidFrame::Skipped { animate } => {
                    if animate {
                        return Ok(0);
                    }
                    return Ok(ui.next_redraw().map_or(-1, |deadline| {
                        let delay = deadline.saturating_duration_since(solor::Instant::now());
                        i64::try_from(delay.as_millis()).unwrap_or(i64::MAX)
                    }));
                }
            };
            if let Some(title) = session.life.pending_a11y_title.borrow_mut().take() {
                session
                    .accessibility
                    .set_title(Some(title), session.scale.0 as f32);
            }
            session.accessibility.sync(ui, session.scale.0 as f32)?;
            session.file_drop.sync_hover(ui)?;
            if session.mouse.hovered() {
                session.life.wake.sync_pointer_icon(
                    env,
                    &mut session.pointer_icon,
                    ui.pointer_cursor(mouse::CURSOR),
                )?;
            }
            session.ime_geometry_ready = true;
            if animate {
                return Ok(animation_delay(schedule));
            }
            Ok(ui.next_redraw().map_or(-1, |deadline| {
                let delay = deadline.saturating_duration_since(solor::Instant::now());
                i64::try_from(delay.as_millis()).unwrap_or(i64::MAX)
            }))
        })
    })
}

extern "system" fn touch(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    action: jint,
    id: jint,
    x: jfloat,
    y: jfloat,
    timestamp: jlong,
) {
    call(&mut env, |_| {
        SESSION.with_borrow_mut(|session| {
            if let Some(session) = session
                && session.has_surface()
                && let Some(ui) = &mut session.ui
            {
                let pointer = PointerSample {
                    id: PointerId(id as u32 as u64),
                    kind: PointerKind::Touch,
                    position: Origin {
                        x: solor::px(x / session.scale.0 as f32),
                        y: solor::px(y / session.scale.0 as f32),
                    },
                    modifiers: Default::default(),
                };
                let event = match action {
                    0 => PointerInput::Down(pointer, PointerButton::Primary),
                    1 => PointerInput::Up(pointer, PointerButton::Primary),
                    2 => PointerInput::Move(pointer),
                    _ => PointerInput::Cancel(pointer.id),
                };
                ui.pointer_at(event, elapsed(&mut session.animation_origin, timestamp))?;
            }
            Ok(())
        })
    })
}

extern "system" fn mouse(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    action: jint,
    device: jint,
    buttons: jint,
    modifier_bits: jint,
    x: jfloat,
    y: jfloat,
    scroll_x: jfloat,
    scroll_y: jfloat,
) {
    call(&mut env, |env| {
        SESSION.with_borrow_mut(|session| {
            if let Some(session) = session
                && session.life.open.get()
                && session.life.is_active()
                && let Some(ui) = &mut session.ui
            {
                let logical = |pixels| solor::px(pixels / session.scale.0 as f32);
                let delta = ScrollDelta {
                    x: logical(scroll_x),
                    y: logical(scroll_y),
                };
                if let Some(action) = mouse::Action::from_android(action, buttons, delta) {
                    let position = Origin {
                        x: logical(x),
                        y: logical(y),
                    };
                    session.mouse.input(
                        device,
                        action,
                        position,
                        modifiers(modifier_bits),
                        |event| ui.event(WindowEvent::Pointer(event)).map(|_| ()),
                    )?;
                    let cursor = if session.mouse.hovered() {
                        ui.pointer_cursor(mouse::CURSOR)
                    } else {
                        Cursor::Default
                    };
                    session
                        .life
                        .wake
                        .sync_pointer_icon(env, &mut session.pointer_icon, cursor)?;
                }
            }
            Ok(())
        })
    });
}

extern "system" fn back(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    phase: jint,
    edge: jint,
    progress: jfloat,
) -> jboolean {
    call(&mut env, |env| {
        let event = match phase {
            0 => BackEvent::Started {
                edge: match edge {
                    0 => Some(BackEdge::Left),
                    1 => Some(BackEdge::Right),
                    _ => None,
                },
            },
            1 => BackEvent::Progress {
                progress: progress.clamp(0., 1.),
            },
            2 => BackEvent::Cancelled,
            3 => BackEvent::Committed,
            _ => return Ok(JNI_FALSE),
        };
        let handled = SESSION.with_borrow_mut(|session| -> Result<bool> {
            let Some(session) = session.as_mut().filter(|s| s.life.open.get()) else {
                return Ok(false);
            };
            let Some(ui) = &mut session.ui else {
                return Ok(false);
            };
            let handled = ui.dispatch_back(event)?;
            session.life.wake.sync_back(
                env,
                &mut session.back_enabled,
                ui.handles_back()? || session.life.close_guard.borrow().is_some(),
            )?;
            Ok(handled)
        })?;
        if handled || event != BackEvent::Committed {
            return Ok(handled.into());
        }
        let guard = SESSION.with_borrow(|session| {
            session
                .as_ref()
                .and_then(|s| s.life.close_guard.borrow().clone())
        });
        Ok(guard.is_some_and(|guard| !guard()).into())
    })
}

extern "system" fn key(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    name: JString<'_>,
    character: jint,
    scan_code: jint,
    modifier_bits: jint,
    down: jboolean,
    repeat: jboolean,
) -> jboolean {
    call(&mut env, |env| {
        let key = if name.is_null() {
            let Some(character) = u32::try_from(character).ok().and_then(char::from_u32) else {
                return Ok(JNI_FALSE);
            };
            Key::Character(character)
        } else {
            let name = String::from(env.get_string(&name)?);
            let Ok(name) = name.parse::<NamedKey>() else {
                return Ok(JNI_FALSE);
            };
            Key::Named(name)
        };
        SESSION.with_borrow_mut(|session| {
            let Some(session) = session.as_mut().filter(|session| session.life.is_active()) else {
                return Ok(JNI_FALSE);
            };
            let Some(ui) = &mut session.ui else {
                return Ok(JNI_FALSE);
            };
            ui.event(WindowEvent::Key(KeyEvent {
                key,
                physical_key: physical_key(scan_code as u32),
                state: if down != JNI_FALSE {
                    KeyState::Down
                } else {
                    KeyState::Up
                },
                repeat: repeat != JNI_FALSE,
                modifiers: modifiers(modifier_bits),
            }))?;
            Ok(JNI_TRUE)
        })
    })
}

fn modifiers(bits: jint) -> Modifiers {
    Modifiers {
        shift: bits & 1 != 0,
        control: bits & 2 != 0,
        alt: bits & 4 != 0,
        meta: bits & 8 != 0,
    }
}
