use super::ffi::{
    CMTime, SendObject, build_url_asset, cg_image_to_video_frame, cmtime_to_duration,
    duration_to_cmtime, kCMTimePositiveInfinity, kCMTimeZero, load_asset_duration,
    opt_nserror_message,
};
use anyhow::{Context, Result, ensure};
use block2::RcBlock;
use futures_channel::oneshot;
use objc2::{msg_send, rc::Retained, runtime::AnyObject};
use objc2_core_graphics::CGImage;
use objc2_foundation::NSError;
use solor_media_core::{MediaSource, SeekMode, VideoFrame, VideoFrameExtractor};
use std::{future::Future, pin::Pin, ptr::NonNull, time::Duration};

pub(crate) struct MacFrameExtractor {
    generator: SendObject,
    duration: Option<Duration>,
}

impl MacFrameExtractor {
    pub(crate) fn open(source: &MediaSource) -> Result<Self> {
        let asset = build_url_asset(source)?;
        let duration = load_asset_duration(&asset);
        #[allow(unsafe_code)]
        // SAFETY: `asset` is an `AVURLAsset` passed to `AVAssetImageGenerator::assetImageGeneratorWithAsset:`.
        let generator: Option<Retained<AnyObject>> = unsafe {
            msg_send![
                objc2::class!(AVAssetImageGenerator),
                assetImageGeneratorWithAsset: &*asset
            ]
        };
        let generator = generator.context("AVAssetImageGenerator could not be created")?;
        #[allow(unsafe_code)]
        // SAFETY: Setting `appliesPreferredTrackTransform` to `YES` ensures display orientation.
        unsafe {
            let _: () = msg_send![&*generator, setAppliesPreferredTrackTransform: true];
        }
        Ok(Self {
            generator: SendObject(generator),
            duration,
        })
    }
}

impl Drop for MacFrameExtractor {
    fn drop(&mut self) {
        #[allow(unsafe_code)]
        // SAFETY: Cancels any queued async image generations before releasing the generator.
        unsafe {
            let _: () = msg_send![self.generator.as_ref(), cancelAllCGImageGeneration];
        }
    }
}

impl VideoFrameExtractor for MacFrameExtractor {
    fn frame_at(
        &mut self,
        position: Duration,
        mode: SeekMode,
    ) -> Pin<Box<dyn Future<Output = Result<VideoFrame>> + '_>> {
        if mode == SeekMode::Accurate
            && let Some(duration) = self.duration
            && position > duration
        {
            return Box::pin(async move {
                Err(anyhow::anyhow!(
                    "requested frame time ({position:?}) exceeds video duration ({duration:?})"
                ))
            });
        }

        let requested = duration_to_cmtime(position);
        #[allow(unsafe_code)]
        // SAFETY: `kCMTimeZero` and `kCMTimePositiveInfinity` are immutable CoreMedia constants.
        let tolerance = unsafe {
            match mode {
                SeekMode::Accurate => kCMTimeZero,
                SeekMode::Preview => kCMTimePositiveInfinity,
            }
        };
        #[allow(unsafe_code)]
        // SAFETY: Configures tolerances on `AVAssetImageGenerator` before dispatching generation.
        unsafe {
            let _: () = msg_send![
                self.generator.as_ref(),
                setRequestedTimeToleranceBefore: tolerance
            ];
            let _: () = msg_send![
                self.generator.as_ref(),
                setRequestedTimeToleranceAfter: tolerance
            ];
        }

        let (tx, rx) = oneshot::channel();
        let tx = std::sync::Mutex::new(Some(tx));
        let handler = RcBlock::new(
            move |image: *mut CGImage, actual_time: CMTime, error: *mut NSError| {
                let Some(sender) = tx.lock().ok().and_then(|mut g| g.take()) else {
                    return;
                };
                let res = if let Some(img_ptr) = NonNull::new(image) {
                    #[allow(unsafe_code)]
                    // SAFETY: Non-null `CGImageRef` is valid for the duration of this completion callback.
                    let img_ref = unsafe { img_ptr.as_ref() };
                    let ts = cmtime_to_duration(actual_time).or(Some(position));
                    cg_image_to_video_frame(img_ref, ts)
                } else {
                    #[allow(unsafe_code)]
                    // SAFETY: Optional `NSError*` supplied by AVFoundation is valid during this callback.
                    let err_ref = NonNull::new(error).map(|p| unsafe { p.as_ref() });
                    Err(opt_nserror_message(
                        err_ref,
                        "AVAssetImageGenerator failed to decode frame",
                    ))
                };
                let _ = sender.send(res);
            },
        );

        #[allow(unsafe_code)]
        // SAFETY: Uses non-deprecated `generateCGImageAsynchronouslyForTime:completionHandler:` (macOS 13+).
        unsafe {
            let _: () = msg_send![
                self.generator.as_ref(),
                generateCGImageAsynchronouslyForTime: requested,
                completionHandler: &*handler
            ];
        }

        Box::pin(async move {
            let frame = rx
                .await
                .context("AVAssetImageGenerator request was cancelled")??;
            ensure!(
                frame.width > 0 && frame.height > 0,
                "decoded frame is empty"
            );
            Ok(frame)
        })
    }
}
