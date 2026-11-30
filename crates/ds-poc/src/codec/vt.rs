//! macOS hardware H.264 encoder via VideoToolbox.

use std::ffi::{c_int, c_void};
use std::ptr::{self, NonNull};
use std::sync::Mutex;

use anyhow::{Context, Result, bail};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_media::{
    CMSampleBuffer, CMTime, CMVideoFormatDescriptionGetH264ParameterSetAtIndex,
    kCMSampleAttachmentKey_NotSync, kCMTimeInvalid, kCMVideoCodecType_H264,
};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferPool,
    CVPixelBufferUnlockBaseAddress, kCVPixelBufferHeightKey, kCVPixelBufferIOSurfacePropertiesKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey, kCVPixelFormatType_32BGRA,
};
use objc2_video_toolbox::{
    VTCompressionSession, VTEncodeInfoFlags, VTSessionCopyProperty, VTSessionSetProperty,
    kVTCompressionPropertyKey_AllowFrameReordering, kVTCompressionPropertyKey_AverageBitRate,
    kVTCompressionPropertyKey_ExpectedFrameRate, kVTCompressionPropertyKey_MaxKeyFrameInterval,
    kVTCompressionPropertyKey_ProfileLevel, kVTCompressionPropertyKey_RealTime,
    kVTCompressionPropertyKey_UsingHardwareAcceleratedVideoEncoder,
    kVTEncodeFrameOptionKey_ForceKeyFrame, kVTProfileLevel_H264_ConstrainedBaseline_AutoLevel,
    kVTVideoEncoderSpecification_EnableLowLatencyRateControl,
};

use super::{Encoded, Params, VideoEncoder, avcc_to_annexb};
use crate::source::RawFrame;

/// What the output callback hands back to `encode`.
type Slot = Mutex<Option<Result<Encoded, String>>>;

pub struct VtEncoder {
    session: CFRetained<VTCompressionSession>,
    // Boxed so its address stays fixed: the callback gets a pointer to it.
    // Declared after `session` so the session is dropped (and stops calling
    // back) before this is freed.
    out: Box<Slot>,
    frame_no: i64,
    fps: i32,
    hardware: bool,
    low_latency: bool,
}

impl VtEncoder {
    pub fn new(p: Params) -> Result<Self> {
        let out: Box<Slot> = Box::new(Mutex::new(None));
        let refcon = &*out as *const Slot as *mut c_void;
        let (w, h) = (p.width as i32, p.height as i32);

        // Source frames: BGRA, IOSurface-backed (lets VideoToolbox read them
        // on the GPU without another copy).
        let empty = CFDictionary::<CFString, CFType>::empty();
        let (fmt, wn, hn) = (
            CFNumber::new_i32(kCVPixelFormatType_32BGRA as i32),
            CFNumber::new_i32(w),
            CFNumber::new_i32(h),
        );
        let attrs = unsafe {
            CFDictionary::<CFString, CFType>::from_slices(
                &[
                    kCVPixelBufferPixelFormatTypeKey,
                    kCVPixelBufferWidthKey,
                    kCVPixelBufferHeightKey,
                    kCVPixelBufferIOSurfacePropertiesKey,
                ],
                &[fmt.as_ref(), wn.as_ref(), hn.as_ref(), empty.as_ref()],
            )
        };
        // Low-latency rate control (macOS 11.3+) is the mode meant for video
        // calls / screen sharing. Some machines (e.g. VMs) don't offer it, so
        // fall back to a normal real-time session.
        let low_latency_spec = unsafe {
            CFDictionary::<CFString, CFBoolean>::from_slices(
                &[kVTVideoEncoderSpecification_EnableLowLatencyRateControl],
                &[CFBoolean::new(true)],
            )
        };

        let mut last_err = 0;
        for spec in [Some(&low_latency_spec), None] {
            let mut raw: *mut VTCompressionSession = ptr::null_mut();
            let status = unsafe {
                VTCompressionSession::create(
                    None,
                    w,
                    h,
                    kCMVideoCodecType_H264,
                    spec.map(|s| s.as_opaque()),
                    Some(attrs.as_opaque()),
                    None,
                    Some(output_callback),
                    refcon,
                    NonNull::from(&mut raw),
                )
            };
            let Some(raw) = NonNull::new(raw).filter(|_| status == 0) else {
                last_err = status;
                continue;
            };
            let session = unsafe { CFRetained::from_raw(raw) };
            let mut enc = Self {
                session,
                out,
                frame_no: 0,
                fps: p.fps.max(1) as i32,
                hardware: false,
                low_latency: spec.is_some(),
            };
            enc.configure(p);
            return Ok(enc);
        }
        bail!("VTCompressionSessionCreate hata kodu {last_err}")
    }

    fn configure(&mut self, p: Params) {
        let s: &CFType = &self.session;
        let set = |key: &CFString, value: &CFType| unsafe {
            // Individual properties may be unsupported (e.g. frame reordering
            // is implied off in low-latency mode); that's fine.
            VTSessionSetProperty(s, key, Some(value));
        };
        let yes = CFBoolean::new(true);
        let no = CFBoolean::new(false);
        unsafe {
            set(kVTCompressionPropertyKey_RealTime, yes);
            set(kVTCompressionPropertyKey_AllowFrameReordering, no);
            // Constrained Baseline: decodable by every H.264 decoder,
            // including the openh264 one on the receiving side.
            set(
                kVTCompressionPropertyKey_ProfileLevel,
                kVTProfileLevel_H264_ConstrainedBaseline_AutoLevel,
            );
            set(
                kVTCompressionPropertyKey_AverageBitRate,
                &CFNumber::new_i32(p.bitrate_bps.min(i32::MAX as u32) as i32),
            );
            set(
                kVTCompressionPropertyKey_ExpectedFrameRate,
                &CFNumber::new_i32(self.fps),
            );
            // No periodic keyframes; the receiver asks when it needs one.
            set(
                kVTCompressionPropertyKey_MaxKeyFrameInterval,
                &CFNumber::new_i32(i32::MAX),
            );
            self.session.prepare_to_encode_frames();

            let mut value: *const CFType = ptr::null();
            let status = VTSessionCopyProperty(
                s,
                kVTCompressionPropertyKey_UsingHardwareAcceleratedVideoEncoder,
                None,
                (&mut value as *mut *const CFType).cast(),
            );
            if let Some(v) = NonNull::new(value as *mut CFType).filter(|_| status == 0) {
                let v = CFRetained::from_raw(v);
                self.hardware = v.downcast_ref::<CFBoolean>().is_some_and(|b| b.as_bool());
            }
        }
    }
}

impl VideoEncoder for VtEncoder {
    fn name(&self) -> String {
        format!(
            "VideoToolbox ({}{})",
            if self.hardware {
                "donanım"
            } else {
                "yazılım"
            },
            if self.low_latency {
                ", düşük gecikme modu"
            } else {
                ""
            }
        )
    }

    fn encode(&mut self, f: &RawFrame, force_keyframe: bool) -> Result<Option<Encoded>> {
        let pool =
            unsafe { self.session.pixel_buffer_pool() }.context("piksel tamponu havuzu yok")?;
        let pb = new_pixel_buffer(&pool)?;
        copy_rgba_to_bgra(f, &pb)?;

        let pts = unsafe { CMTime::new(self.frame_no, self.fps) };
        self.frame_no += 1;
        let props = force_keyframe.then(|| unsafe {
            CFDictionary::<CFString, CFBoolean>::from_slices(
                &[kVTEncodeFrameOptionKey_ForceKeyFrame],
                &[CFBoolean::new(true)],
            )
        });
        let status = unsafe {
            self.session.encode_frame(
                &pb,
                pts,
                kCMTimeInvalid,
                props.as_deref().map(|d| d.as_opaque()),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if status != 0 {
            bail!("VTCompressionSessionEncodeFrame hata kodu {status}");
        }
        // Wait for this frame instead of letting the encoder pipeline frames
        // (pipelining would add a frame of latency).
        unsafe { self.session.complete_frames(pts) };

        match self.out.lock().unwrap().take() {
            Some(Ok(e)) => Ok(Some(e)),
            Some(Err(e)) => bail!(e),
            None => Ok(None), // dropped by the encoder
        }
    }
}

impl Drop for VtEncoder {
    fn drop(&mut self) {
        // Stop callbacks before `out` is freed.
        unsafe { self.session.invalidate() };
    }
}

fn new_pixel_buffer(pool: &CVPixelBufferPool) -> Result<CFRetained<CVPixelBuffer>> {
    let mut raw: *mut CVPixelBuffer = ptr::null_mut();
    let status =
        unsafe { CVPixelBufferPool::create_pixel_buffer(None, pool, NonNull::from(&mut raw)) };
    let raw = NonNull::new(raw)
        .filter(|_| status == 0)
        .with_context(|| format!("piksel tamponu alınamadı ({status})"))?;
    Ok(unsafe { CFRetained::from_raw(raw) })
}

fn copy_rgba_to_bgra(f: &RawFrame, pb: &CVPixelBuffer) -> Result<()> {
    unsafe {
        if CVPixelBufferLockBaseAddress(pb, CVPixelBufferLockFlags(0)) != 0 {
            bail!("piksel tamponu kilitlenemedi");
        }
        let base = CVPixelBufferGetBaseAddress(pb) as *mut u8;
        let stride = CVPixelBufferGetBytesPerRow(pb);
        if !base.is_null() && stride >= f.width * 4 {
            for (y, src) in f.rgba.chunks_exact(f.width * 4).enumerate().take(f.height) {
                let dst = std::slice::from_raw_parts_mut(base.add(y * stride), f.width * 4);
                for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                    d.copy_from_slice(&[s[2], s[1], s[0], s[3]]);
                }
            }
        }
        CVPixelBufferUnlockBaseAddress(pb, CVPixelBufferLockFlags(0));
        if base.is_null() {
            bail!("piksel tamponu adresi boş");
        }
    }
    Ok(())
}

unsafe extern "C-unwind" fn output_callback(
    refcon: *mut c_void,
    _source_frame: *mut c_void,
    status: i32,
    _flags: VTEncodeInfoFlags,
    sample: *mut CMSampleBuffer,
) {
    let slot = unsafe { &*(refcon as *const Slot) };
    let result = if status != 0 {
        Some(Err(format!("VideoToolbox kodlama hatası {status}")))
    } else if sample.is_null() {
        None // frame dropped
    } else {
        unsafe { to_annexb(&*sample) }.map(Ok)
    };
    *slot.lock().unwrap() = result;
}

unsafe fn to_annexb(sample: &CMSampleBuffer) -> Option<Encoded> {
    unsafe {
        let keyframe = !is_not_sync(sample);
        let mut data = Vec::new();
        let mut len_size: c_int = 4;
        if let Some(fd) = sample.format_description() {
            let mut count = 0usize;
            CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                &fd,
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut count,
                &mut len_size,
            );
            // SPS + PPS go in front of every keyframe so a receiver that
            // joins late can start decoding there.
            if keyframe {
                for i in 0..count {
                    let (mut p, mut n): (*const u8, usize) = (ptr::null(), 0);
                    let st = CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                        &fd,
                        i,
                        &mut p,
                        &mut n,
                        ptr::null_mut(),
                        ptr::null_mut(),
                    );
                    if st == 0 && !p.is_null() {
                        data.extend_from_slice(&[0, 0, 0, 1]);
                        data.extend_from_slice(std::slice::from_raw_parts(p, n));
                    }
                }
            }
        }
        let block = sample.data_buffer()?;
        let len = block.data_length();
        let mut avcc = vec![0u8; len];
        if block.copy_data_bytes(0, len, NonNull::new(avcc.as_mut_ptr().cast())?) != 0 {
            return None;
        }
        avcc_to_annexb(&avcc, len_size.clamp(1, 4) as usize, &mut data);
        Some(Encoded { data, keyframe })
    }
}

/// A sample is a keyframe unless its attachments say `NotSync = true`.
unsafe fn is_not_sync(sample: &CMSampleBuffer) -> bool {
    unsafe {
        let Some(arr) = sample.sample_attachments_array(false) else {
            return false;
        };
        if arr.count() == 0 {
            return false;
        }
        let dict = arr.value_at_index(0) as *const CFDictionary;
        let Some(dict) = dict.as_ref() else {
            return false;
        };
        let v = dict.value((kCMSampleAttachmentKey_NotSync as *const CFString).cast())
            as *const CFBoolean;
        v.as_ref().is_some_and(|b| b.as_bool())
    }
}
