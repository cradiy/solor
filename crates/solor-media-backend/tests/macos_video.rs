//! Integration test for macOS AVFoundation playback and independent frame extraction.

#[cfg(not(all(target_os = "macos", feature = "video")))]
fn main() {}

#[cfg(all(target_os = "macos", feature = "video"))]
fn main() -> anyhow::Result<()> {
    use objc2_core_foundation::{CFRunLoop, kCFRunLoopDefaultMode};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    let done = Arc::new(AtomicBool::new(false));
    let done_worker = done.clone();
    let handle = std::thread::spawn(move || {
        let res = macos::avfoundation_opens_seeks_steps_plays_and_extracts_frames();
        done_worker.store(true, Ordering::Release);
        res
    });

    while !done.load(Ordering::Acquire) {
        #[allow(unsafe_code)]
        // SAFETY: `kCFRunLoopDefaultMode` is an immutable CoreFoundation constant;
        // pumping the main RunLoop lets AVFoundation deliver readiness and seek events
        // while the playback test executes on its worker thread.
        let mode = unsafe { kCFRunLoopDefaultMode };
        CFRunLoop::run_in_mode(mode, 0.01, false);
    }

    handle
        .join()
        .map_err(|_| anyhow::anyhow!("macos_video worker thread panicked"))?
}

#[cfg(all(target_os = "macos", feature = "video"))]
mod macos {
    use anyhow::{Context, Result};
    use block2::RcBlock;
    use objc2::{
        Encode, Encoding, RefEncode, msg_send,
        rc::Retained,
        runtime::{AnyObject, Bool},
    };
    use objc2_foundation::{NSDictionary, NSError, NSNumber, NSString, NSURL};
    use solor_media_backend::SystemVideoBackend;
    use solor_media_core::{
        MediaSource, SeekMode, VideoBackend, VideoEvent, VideoOpenCancellation,
    };
    use std::{
        ffi::c_void,
        path::{Path, PathBuf},
        sync::{Arc, Condvar, Mutex},
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    const K_CV_PIXEL_FORMAT_32_BGRA: u32 = u32::from_be_bytes(*b"BGRA");

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct TestCMTime {
        value: i64,
        timescale: i32,
        flags: u32,
        epoch: i64,
    }

    #[allow(unsafe_code)]
    // SAFETY: Matches Apple CoreMedia's `@encode(CMTime)` (`{?=qiIq}`).
    unsafe impl objc2::Encode for TestCMTime {
        const ENCODING: Encoding = Encoding::Struct(
            "?",
            &[i64::ENCODING, i32::ENCODING, u32::ENCODING, i64::ENCODING],
        );
    }

    #[allow(unsafe_code)]
    // SAFETY: Pointer encoding for `TestCMTime*`.
    unsafe impl RefEncode for TestCMTime {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
    }

    #[repr(C)]
    struct CVBuffer {
        _private: [u8; 0],
    }

    #[allow(unsafe_code)]
    // SAFETY: Matches Apple CoreVideo's `CVPixelBufferRef` encoding `^{__CVBuffer=}`.
    unsafe impl RefEncode for CVBuffer {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("__CVBuffer", &[]));
    }

    type CVPixelBufferRef = *mut CVBuffer;

    #[allow(unsafe_code)]
    #[link(name = "AVFoundation", kind = "framework")]
    unsafe extern "C" {
        static AVFileTypeQuickTimeMovie: &'static NSString;
        static AVMediaTypeVideo: &'static NSString;
        static AVVideoCodecKey: &'static NSString;
        static AVVideoCodecTypeJPEG: &'static NSString;
        static AVVideoWidthKey: &'static NSString;
        static AVVideoHeightKey: &'static NSString;
    }

    #[allow(unsafe_code)]
    #[link(name = "CoreVideo", kind = "framework")]
    unsafe extern "C" {
        fn CVPixelBufferCreate(
            allocator: *const c_void,
            width: usize,
            height: usize,
            pixel_format_type: u32,
            pixel_buffer_attributes: *const c_void,
            pixel_buffer_out: *mut CVPixelBufferRef,
        ) -> i32;
        fn CVPixelBufferLockBaseAddress(pixel_buffer: CVPixelBufferRef, lock_flags: u64) -> i32;
        fn CVPixelBufferUnlockBaseAddress(pixel_buffer: CVPixelBufferRef, lock_flags: u64) -> i32;
        fn CVPixelBufferGetBaseAddress(pixel_buffer: CVPixelBufferRef) -> *mut c_void;
        fn CVPixelBufferGetBytesPerRow(pixel_buffer: CVPixelBufferRef) -> usize;
        fn CVPixelBufferRelease(pixel_buffer: CVPixelBufferRef);
    }

    struct TempMov {
        path: PathBuf,
    }

    impl Drop for TempMov {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    fn write_test_mov(path: &Path) -> Result<()> {
        let url = NSURL::from_file_path(path).context("invalid output path")?;
        let width = 16_usize;
        let height = 16_usize;

        #[allow(unsafe_code)]
        // SAFETY: Uses Apple AVFoundation `AVAssetWriter` + `AVVideoCodecTypeJPEG` at 16x16, 2fps.
        unsafe {
            let mut err: *mut NSError = std::ptr::null_mut();
            let writer: Option<Retained<AnyObject>> = {
                let alloc: objc2::rc::Allocated<AnyObject> =
                    msg_send![objc2::class!(AVAssetWriter), alloc];
                msg_send![
                    alloc,
                    initWithURL: &*url,
                    fileType: AVFileTypeQuickTimeMovie,
                    error: &mut err
                ]
            };
            let writer = writer.context("AVAssetWriter init failed")?;

            let codec_val: &AnyObject = AVVideoCodecTypeJPEG;
            let width_num = NSNumber::numberWithUnsignedInteger(width);
            let height_num = NSNumber::numberWithUnsignedInteger(height);
            let settings = NSDictionary::from_slices(
                &[AVVideoCodecKey, AVVideoWidthKey, AVVideoHeightKey],
                &[codec_val, &*width_num, &*height_num],
            );

            let input: Retained<AnyObject> = msg_send![
                objc2::class!(AVAssetWriterInput),
                assetWriterInputWithMediaType: AVMediaTypeVideo,
                outputSettings: Some(&*settings)
            ];

            let adaptor: Retained<AnyObject> = msg_send![
                objc2::class!(AVAssetWriterInputPixelBufferAdaptor),
                assetWriterInputPixelBufferAdaptorWithAssetWriterInput: &*input,
                sourcePixelBufferAttributes: Option::<&AnyObject>::None
            ];

            let added: Bool = msg_send![&*writer, canAddInput: &*input];
            anyhow::ensure!(added.as_bool(), "AVAssetWriter rejected video input");
            let _: () = msg_send![&*writer, addInput: &*input];

            let started: Bool = msg_send![&*writer, startWriting];
            if !started.as_bool() {
                let w_err: Option<Retained<NSError>> = msg_send![&*writer, error];
                let detail = w_err
                    .map(|e| e.localizedDescription().to_string())
                    .unwrap_or_else(|| "unknown writer error".to_owned());
                anyhow::bail!("AVAssetWriter failed to start writing: {detail}");
            }

            let zero = TestCMTime {
                value: 0,
                timescale: 2,
                flags: 1,
                epoch: 0,
            };
            let _: () = msg_send![&*writer, startSessionAtSourceTime: zero];

            for frame_idx in 0_i64..8_i64 {
                while {
                    let ready: Bool = msg_send![&*input, isReadyForMoreMediaData];
                    !ready.as_bool()
                } {
                    std::thread::sleep(Duration::from_millis(5));
                }
                let mut pb: CVPixelBufferRef = std::ptr::null_mut();
                let cv_status = CVPixelBufferCreate(
                    std::ptr::null(),
                    width,
                    height,
                    K_CV_PIXEL_FORMAT_32_BGRA,
                    std::ptr::null(),
                    &mut pb,
                );
                anyhow::ensure!(
                    cv_status == 0 && !pb.is_null(),
                    "CVPixelBufferCreate failed (status {cv_status})"
                );
                CVPixelBufferLockBaseAddress(pb, 0);
                let base = CVPixelBufferGetBaseAddress(pb).cast::<u8>();
                let stride = CVPixelBufferGetBytesPerRow(pb);
                let bgra: [u8; 4] = if frame_idx % 2 == 0 {
                    [255, 0, 0, 255]
                } else {
                    [0, 0, 255, 255]
                };
                for row in 0..height {
                    let row_ptr = base.add(row * stride);
                    for col in 0..width {
                        std::ptr::copy_nonoverlapping(bgra.as_ptr(), row_ptr.add(col * 4), 4);
                    }
                }
                CVPixelBufferUnlockBaseAddress(pb, 0);

                let pts = TestCMTime {
                    value: frame_idx,
                    timescale: 2,
                    flags: 1,
                    epoch: 0,
                };
                let ok: Bool =
                    msg_send![&*adaptor, appendPixelBuffer: pb, withPresentationTime: pts];
                CVPixelBufferRelease(pb);
                anyhow::ensure!(
                    ok.as_bool(),
                    "appendPixelBuffer failed at frame {frame_idx}"
                );
            }

            let end_time = TestCMTime {
                value: 8,
                timescale: 2,
                flags: 1,
                epoch: 0,
            };
            let _: () = msg_send![&*input, markAsFinished];
            let _: () = msg_send![&*writer, endSessionAtSourceTime: end_time];

            let done = Arc::new((Mutex::new(false), Condvar::new()));
            let done_cb = done.clone();
            let finish_block = RcBlock::new(move || {
                let (lock, cvar) = &*done_cb;
                if let Ok(mut guard) = lock.lock() {
                    *guard = true;
                    cvar.notify_all();
                }
            });
            let _: () = msg_send![&*writer, finishWritingWithCompletionHandler: &*finish_block];
            let (lock, cvar) = &*done;
            if let Ok(guard) = lock.lock() {
                let _ = cvar.wait_timeout_while(guard, Duration::from_secs(10), |d| !*d);
            }
            let status: isize = msg_send![&*writer, status];
            if status != 2 {
                let w_err: Option<Retained<NSError>> = msg_send![&*writer, error];
                let detail = w_err
                    .map(|e| e.localizedDescription().to_string())
                    .unwrap_or_else(|| "unknown writer error".to_owned());
                anyhow::bail!("AVAssetWriter finished with status {status}: {detail}");
            }
        }
        Ok(())
    }

    pub(super) fn avfoundation_opens_seeks_steps_plays_and_extracts_frames() -> Result<()> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = PathBuf::from(format!(
            "/tmp/solor-macos-video-test-{}-{nanos}.mov",
            std::process::id()
        ));
        let _temp = TempMov { path: path.clone() };
        write_test_mov(&path)?;

        let source = MediaSource::File(path);
        let mut backend = SystemVideoBackend::default();
        let (frames_tx, frames_rx) = std::sync::mpsc::channel();
        let mut playback = backend.open(
            &source,
            Arc::new(move |event| {
                if let VideoEvent::Frame(frame) = event {
                    let _ = frames_tx.send(frame);
                }
            }),
            &VideoOpenCancellation::default(),
        )?;

        let initial_frame = frames_rx
            .recv_timeout(Duration::from_secs(2))
            .context("missing initial paused video frame")?;
        assert_eq!((initial_frame.width, initial_frame.height), (16, 16));
        assert!(playback.is_seekable());
        let duration = playback.duration().context("missing movie duration")?;
        assert!(duration >= Duration::from_secs(3));

        // Independent frame extractor seeks accurately without perturbing playback position.
        let mut extractor = backend.open_frame_extractor(&source)?;
        let position_before = playback.position().context("missing playback position")?;
        block_on(async {
            let first = extractor
                .frame_at(Duration::ZERO, SeekMode::Accurate)
                .await?;
            let later = extractor
                .frame_at(Duration::from_millis(1500), SeekMode::Accurate)
                .await?;
            assert_ne!(first.rgba, later.rgba);
            assert!(
                extractor
                    .frame_at(Duration::from_secs(9), SeekMode::Accurate)
                    .await
                    .is_err()
            );
            let back = extractor
                .frame_at(Duration::ZERO, SeekMode::Accurate)
                .await?;
            assert_eq!(back.rgba, first.rgba);
            Ok::<(), anyhow::Error>(())
        })?;
        assert_eq!(playback.position(), Some(position_before));

        // Session seek while paused, next_frame step, play, pause, stop.
        playback.seek(Duration::from_millis(1500), SeekMode::Accurate)?;
        let seek_pos = playback.position().context("missing seek position")?;
        assert!(seek_pos >= Duration::from_secs(1));

        playback.next_frame()?;
        playback.play()?;
        let played = loop {
            let frame = frames_rx
                .recv_timeout(Duration::from_secs(4))
                .context("timed out waiting for played video frame")?;
            if frame.timestamp.is_some_and(|ts| ts > seek_pos) {
                break frame;
            }
        };
        assert!(played.timestamp.unwrap_or_default() > seek_pos);
        playback.pause()?;
        playback.stop()?;
        Ok(())
    }

    struct ThreadWaker(std::thread::Thread);

    impl std::task::Wake for ThreadWaker {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }

    fn block_on<F: std::future::Future>(fut: F) -> F::Output {
        let mut fut = std::pin::pin!(fut);
        let waker = std::task::Waker::from(Arc::new(ThreadWaker(std::thread::current())));
        let mut cx = std::task::Context::from_waker(&waker);
        loop {
            match fut.as_mut().poll(&mut cx) {
                std::task::Poll::Ready(output) => return output,
                std::task::Poll::Pending => std::thread::park(),
            }
        }
    }
}
