use super::{HOST, Host, local_location};
use crate::bridge::scoped_jni;
use anyhow::{Context, Result, ensure};
use jni::objects::{GlobalRef, JByteArray, JValue};
use solor_media_core::{MediaSource, SeekMode, VideoFrame, VideoFrameExtractor};
use std::{
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};

pub(super) struct AndroidFrameExtractor {
    inner: Arc<Mutex<ExtractorState>>,
    _source: MediaSource,
}

struct ExtractorState {
    host: Arc<Host>,
    extractor: GlobalRef,
}

impl AndroidFrameExtractor {
    pub(super) fn open(source: &MediaSource) -> Result<Self> {
        let (location, document) = local_location(source)?;
        let host = HOST
            .lock()
            .unwrap()
            .clone()
            .context("Android media host is unavailable")?;
        let extractor = {
            let mut env = host.vm.attach_current_thread()?;
            scoped_jni(&mut env, "opening Android video frame extractor", |env| {
                let location = env.new_string(location)?;
                let object = env
                    .call_method(
                        &host.object,
                        "openFrameExtractor",
                        "(Ljava/lang/String;Z)Ldev/solor/android/VideoFrameExtractor;",
                        &[JValue::Object(&location), JValue::Bool(document.into())],
                    )?
                    .l()?;
                ensure!(!object.is_null(), "Android media host is closed");
                Ok(env.new_global_ref(object)?)
            })?
        };
        Ok(Self {
            inner: Arc::new(Mutex::new(ExtractorState { host, extractor })),
            _source: source.clone(),
        })
    }
}

impl ExtractorState {
    fn frame_at(&mut self, position: Duration, mode: SeekMode) -> Result<VideoFrame> {
        let micros = i64::try_from(position.as_micros())
            .context("requested Android video frame time exceeds supported range")?;
        let preview = mode == SeekMode::Preview;
        let mut env = self.host.vm.attach_current_thread()?;
        scoped_jni(&mut env, "extracting Android video frame", |env| {
            let result = env
                .call_method(
                    &self.extractor,
                    "frameAt",
                    "(JZ)Ldev/solor/android/ExtractedVideoFrame;",
                    &[JValue::Long(micros), JValue::Bool(preview.into())],
                )?
                .l()?;
            ensure!(
                !result.is_null(),
                "Android video frame extractor returned null"
            );
            let width = u32::try_from(env.get_field(&result, "width", "I")?.i()?)?;
            let height = u32::try_from(env.get_field(&result, "height", "I")?.i()?)?;
            ensure!(
                width > 0 && height > 0,
                "invalid Android extracted video frame dimensions"
            );
            let timestamp_micros = env.get_field(&result, "timestampMicros", "J")?.j()?;
            let timestamp = u64::try_from(timestamp_micros)
                .ok()
                .map(Duration::from_micros);
            let pixels = env.get_field(&result, "rgba", "[B")?.l()?;
            ensure!(!pixels.is_null(), "missing Android extracted video pixels");
            let pixels = JByteArray::from(pixels);
            let expected = width
                .checked_mul(height)
                .and_then(|area| area.checked_mul(4));
            ensure!(
                expected == u32::try_from(env.get_array_length(&pixels)?).ok(),
                "invalid Android extracted video pixel buffer"
            );
            let rgba = env.convert_byte_array(&pixels)?;
            Ok(VideoFrame {
                width,
                height,
                timestamp,
                rgba: rgba.into(),
            })
        })
    }
}

impl Drop for ExtractorState {
    fn drop(&mut self) {
        let result = self
            .host
            .vm
            .attach_current_thread()
            .map_err(Into::into)
            .and_then(|mut env| {
                scoped_jni(&mut env, "closing Android video frame extractor", |env| {
                    env.call_method(&self.extractor, "close", "()V", &[])?;
                    Ok(())
                })
            });
        if let Err(error) = result {
            log::warn!("Could not close Android video frame extractor: {error:#}");
        }
    }
}

impl VideoFrameExtractor for AndroidFrameExtractor {
    fn frame_at(
        &mut self,
        position: Duration,
        mode: SeekMode,
    ) -> Pin<Box<dyn Future<Output = Result<VideoFrame>> + '_>> {
        let inner = self.inner.clone();
        Box::pin(async move {
            solor_io::run_blocking(move || inner.lock().unwrap().frame_at(position, mode)).await?
        })
    }
}
