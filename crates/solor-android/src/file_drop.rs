mod hover;

use super::AndroidWindow;
use super::{SESSION, WindowLife, bridge::call, documents};
use anyhow::Result;
use futures::{StreamExt, future::LocalBoxFuture, stream::FuturesOrdered};
use hover::Hover;
use jni::{
    JNIEnv,
    objects::{JClass, JObjectArray},
    sys::{JNI_FALSE, JNI_TRUE, jboolean, jfloat},
};
use solor::{
    NodeId,
    layout::Origin,
    platform::{WindowEvent, WindowHandler},
    px,
};
use solor_io::FileHandle;
use std::task::{Context, Poll, Waker};

type ResolvedDrop = (NodeId, Result<Vec<FileHandle>>);

#[derive(Default)]
pub(super) struct FileDrop {
    position: Option<Origin>,
    hover: Hover,
    pending: FuturesOrdered<LocalBoxFuture<'static, ResolvedDrop>>,
}

impl FileDrop {
    pub(super) fn sync_hover(&mut self, ui: &mut AndroidWindow) -> Result<()> {
        let target = self
            .position
            .and_then(|position| ui.file_handle_drop_target(position));
        if let Some(changes) = self.hover.update(target) {
            for (target, hovered) in changes {
                if let Some(target) = target {
                    ui.event(WindowEvent::FileDropHover { target, hovered })?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn poll(
        &mut self,
        ui: &mut AndroidWindow,
        waker: &Waker,
        life: &WindowLife,
    ) -> Result<()> {
        let mut context = Context::from_waker(waker);
        while life.open.get()
            && let Poll::Ready(Some((target, files))) = self.pending.poll_next_unpin(&mut context)
        {
            match files {
                Ok(files) if !files.is_empty() => {
                    ui.drop_file_handles(target, &files)?;
                }
                Ok(_) => {}
                Err(error) => log::warn!("Unable to receive Android file drop: {error:#}"),
            }
        }
        Ok(())
    }
}

pub(super) extern "system" fn hover(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    inside: jboolean,
    x: jfloat,
    y: jfloat,
) -> jboolean {
    call(&mut env, |_| {
        SESSION.with_borrow_mut(|session| {
            let Some(session) = session.as_mut().filter(|session| session.life.open.get()) else {
                return Ok(JNI_FALSE);
            };
            let has_surface = session.has_surface();
            let Some(ui) = &mut session.ui else {
                return Ok(JNI_FALSE);
            };
            let position = (inside != JNI_FALSE && has_surface).then(|| {
                let density = session.scale.0 as f32;
                Origin {
                    x: px(x / density),
                    y: px(y / density),
                }
            });
            session.file_drop.position = position;
            session.file_drop.sync_hover(ui)?;
            Ok(if session.file_drop.hover.target.is_some() {
                JNI_TRUE
            } else {
                JNI_FALSE
            })
        })
    })
}

pub(super) extern "system" fn drop_files(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    files: JObjectArray<'_>,
) -> jboolean {
    call(&mut env, |env| {
        SESSION.with_borrow_mut(|session| {
            let Some(session) = session
                .as_mut()
                .filter(|session| session.life.open.get() && session.has_surface())
            else {
                return Ok(JNI_FALSE);
            };
            let Some(target) = session.file_drop.hover.target else {
                return Ok(JNI_FALSE);
            };
            // Capture the recipient at release while provider I/O runs on a worker.
            let files = documents::transferred_files(env, &files, "receiving Android file drop")?;
            session
                .file_drop
                .pending
                .push_back(Box::pin(async move { (target, files.await) }));
            session.life.wake.request();
            Ok(JNI_TRUE)
        })
    })
}
