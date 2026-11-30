//! Windows H.264 encoder via Media Foundation. Picks the GPU vendor's
//! hardware encoder (NVIDIA / Intel / AMD) when present, else Microsoft's
//! software encoder.

use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{Interface, PWSTR};

use super::{Encoded, Params, VideoEncoder, rgba_to_nv12};
use crate::source::RawFrame;

pub struct MfEncoder {
    mft: IMFTransform,
    activate: IMFActivate,
    /// Present for asynchronous MFTs (all hardware encoders are async).
    events: Option<IMFMediaEventGenerator>,
    codec_api: Option<ICodecAPI>,
    name: String,
    hardware: bool,
    /// Inputs the async MFT asked for (METransformNeedInput) and we haven't sent yet.
    pending_inputs: u32,
    provides_samples: bool,
    out_buf_size: u32,
    frame_no: i64,
    frame_dur: i64,
    fps: i64,
    nv12: Vec<u8>,
    /// SPS/PPS, prepended to keyframes that don't carry them.
    seq_header: Option<Vec<u8>>,
}

impl MfEncoder {
    pub fn new(p: Params) -> Result<Self> {
        unsafe {
            // Ignore the result: COM may already be initialised on this thread.
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).context("MFStartup")?;
        }
        let mut errors = Vec::new();
        for (flags, hardware) in [
            (
                MFT_ENUM_FLAG_HARDWARE.0 | MFT_ENUM_FLAG_SORTANDFILTER.0,
                true,
            ),
            (
                MFT_ENUM_FLAG_SYNCMFT.0 | MFT_ENUM_FLAG_SORTANDFILTER.0,
                false,
            ),
        ] {
            for activate in enumerate(MFT_ENUM_FLAG(flags))? {
                match Self::open(activate, p, hardware) {
                    Ok(enc) => return Ok(enc),
                    Err(e) => errors.push(format!("{e:#}")),
                }
            }
        }
        bail!("uygun H.264 kodlayıcı bulunamadı [{}]", errors.join("; "))
    }

    fn open(activate: IMFActivate, p: Params, hardware: bool) -> Result<Self> {
        unsafe {
            let name = friendly_name(&activate).unwrap_or_else(|| "?".into());
            let mft: IMFTransform = activate
                .ActivateObject()
                .with_context(|| format!("{name}: açılamadı"))?;
            let attrs = mft.GetAttributes().ok();
            let is_async = attrs
                .as_ref()
                .and_then(|a| a.GetUINT32(&MF_TRANSFORM_ASYNC).ok())
                .unwrap_or(0)
                != 0;
            if let Some(a) = &attrs {
                if is_async {
                    a.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)
                        .with_context(|| format!("{name}: async kilidi"))?;
                }
                let _ = a.SetUINT32(&MF_LOW_LATENCY, 1);
            }

            let codec_api: Option<ICodecAPI> = mft.cast().ok();
            if let Some(api) = &codec_api {
                // Best effort: not every encoder supports every knob.
                let _ = api.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(true));
                let _ = api.SetValue(
                    &CODECAPI_AVEncCommonRateControlMode,
                    &VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32),
                );
                let _ = api.SetValue(
                    &CODECAPI_AVEncCommonMeanBitRate,
                    &VARIANT::from(p.bitrate_bps),
                );
                // Very long GOP: keyframes only when the receiver asks.
                let _ = api.SetValue(
                    &CODECAPI_AVEncMPVGOPSize,
                    &VARIANT::from(p.fps.max(1) * 3600),
                );
            }

            let (w, h, fps) = (p.width as u64, p.height as u64, p.fps.max(1) as u64);
            let out_type = MFCreateMediaType()?;
            out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            out_type.SetUINT32(&MF_MT_AVG_BITRATE, p.bitrate_bps)?;
            out_type.SetUINT64(&MF_MT_FRAME_SIZE, w << 32 | h)?;
            out_type.SetUINT64(&MF_MT_FRAME_RATE, fps << 32 | 1)?;
            out_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            // Baseline: decodable by every H.264 decoder, including openh264.
            out_type.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base.0 as u32)?;
            mft.SetOutputType(0, &out_type, 0)
                .with_context(|| format!("{name}: çıkış türü"))?;

            let in_type = MFCreateMediaType()?;
            in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            in_type.SetUINT64(&MF_MT_FRAME_SIZE, w << 32 | h)?;
            in_type.SetUINT64(&MF_MT_FRAME_RATE, fps << 32 | 1)?;
            in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            mft.SetInputType(0, &in_type, 0)
                .with_context(|| format!("{name}: giriş türü (NV12)"))?;

            let info = mft.GetOutputStreamInfo(0)?;
            let provides_samples = info.dwFlags
                & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0)
                    as u32
                != 0;
            let events = if is_async {
                Some(mft.cast::<IMFMediaEventGenerator>()?)
            } else {
                None
            };

            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;

            Ok(Self {
                mft,
                activate,
                events,
                codec_api,
                name,
                hardware,
                pending_inputs: 0,
                provides_samples,
                out_buf_size: info.cbSize.max((w * h * 3 / 2) as u32),
                frame_no: 0,
                frame_dur: 10_000_000 / fps as i64,
                fps: fps as i64,
                nv12: Vec::new(),
                seq_header: None,
            })
        }
    }

    fn input_sample(&mut self, f: &RawFrame) -> Result<IMFSample> {
        rgba_to_nv12(f, &mut self.nv12);
        unsafe {
            let buf = MFCreateMemoryBuffer(self.nv12.len() as u32)?;
            let mut ptr = std::ptr::null_mut();
            buf.Lock(&mut ptr, None, None)?;
            std::ptr::copy_nonoverlapping(self.nv12.as_ptr(), ptr, self.nv12.len());
            buf.Unlock()?;
            buf.SetCurrentLength(self.nv12.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buf)?;
            sample.SetSampleTime(self.frame_no * 10_000_000 / self.fps)?;
            sample.SetSampleDuration(self.frame_dur)?;
            self.frame_no += 1;
            Ok(sample)
        }
    }

    /// One ProcessOutput call. `Ok(None)` = the encoder has nothing yet.
    fn pull_output(&mut self) -> Result<Option<Encoded>> {
        unsafe {
            let provided = if self.provides_samples {
                None
            } else {
                let s = MFCreateSample()?;
                s.AddBuffer(&MFCreateMemoryBuffer(self.out_buf_size)?)?;
                Some(s)
            };
            let mut out = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: ManuallyDrop::new(provided),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            }];
            let mut status = 0;
            let r = self.mft.ProcessOutput(0, &mut out, &mut status);
            let sample = ManuallyDrop::take(&mut out[0].pSample);
            drop(ManuallyDrop::take(&mut out[0].pEvents));
            match r {
                Ok(()) => {}
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    // The encoder changed its output format; accept it.
                    let t = self.mft.GetOutputAvailableType(0, 0)?;
                    self.mft.SetOutputType(0, &t, 0)?;
                    self.seq_header = None;
                    return Ok(None);
                }
                Err(e) => return Err(e).context("ProcessOutput"),
            }
            let Some(sample) = sample else {
                return Ok(None);
            };
            let keyframe = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
            let buf = sample.ConvertToContiguousBuffer()?;
            let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
            buf.Lock(&mut ptr, None, Some(&mut len))?;
            let mut data = std::slice::from_raw_parts(ptr, len as usize).to_vec();
            buf.Unlock()?;
            if keyframe
                && !has_nal_type(&data, 7)
                && let Some(seq) = self.sequence_header()
            {
                data.splice(0..0, seq);
            }
            Ok(Some(Encoded { data, keyframe }))
        }
    }

    /// SPS/PPS from the output media type (Annex-B), cached.
    fn sequence_header(&mut self) -> Option<Vec<u8>> {
        if self.seq_header.is_none() {
            unsafe {
                let t = self.mft.GetOutputCurrentType(0).ok()?;
                let n = t.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER).ok()?;
                let mut blob = vec![0u8; n as usize];
                t.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut blob, None)
                    .ok()?;
                self.seq_header = Some(blob);
            }
        }
        self.seq_header.clone()
    }

    fn encode_sync(&mut self, sample: &IMFSample) -> Result<Option<Encoded>> {
        unsafe {
            self.mft
                .ProcessInput(0, sample, 0)
                .context("ProcessInput")?
        };
        let mut last = None;
        while let Some(e) = self.pull_output()? {
            last = Some(e);
        }
        Ok(last)
    }

    fn encode_async(
        &mut self,
        events: &IMFMediaEventGenerator,
        sample: &IMFSample,
    ) -> Result<Option<Encoded>> {
        let mut got = None;
        // Wait until the encoder accepts input.
        while self.pending_inputs == 0 {
            let ev = unsafe { events.GetEvent(MF_EVENT_FLAG_NONE)? };
            self.handle_event(&ev, &mut got)?;
        }
        unsafe {
            self.mft
                .ProcessInput(0, sample, 0)
                .context("ProcessInput")?
        };
        self.pending_inputs -= 1;

        // Collect this frame's output. Hardware encoders in low-latency mode
        // answer within a few ms; don't wait forever if one buffers instead.
        let deadline = Instant::now() + Duration::from_millis(100);
        loop {
            match unsafe { events.GetEvent(MF_EVENT_FLAG_NO_WAIT) } {
                Ok(ev) => self.handle_event(&ev, &mut got)?,
                Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => {
                    if got.is_some() || Instant::now() >= deadline {
                        break;
                    }
                    std::thread::sleep(Duration::from_micros(200));
                }
                Err(e) => return Err(e).context("GetEvent"),
            }
        }
        Ok(got)
    }

    fn handle_event(&mut self, ev: &IMFMediaEvent, got: &mut Option<Encoded>) -> Result<()> {
        let kind = unsafe { ev.GetType()? } as i32;
        if kind == METransformNeedInput.0 {
            self.pending_inputs += 1;
        } else if kind == METransformHaveOutput.0
            && let Some(e) = self.pull_output()?
        {
            // Keep a keyframe flag if several outputs merge into one send.
            let keyframe = e.keyframe || got.as_ref().is_some_and(|g| g.keyframe);
            let mut data = got.take().map(|g| g.data).unwrap_or_default();
            data.extend_from_slice(&e.data);
            *got = Some(Encoded { data, keyframe });
        }
        Ok(())
    }
}

impl VideoEncoder for MfEncoder {
    fn name(&self) -> String {
        format!(
            "Media Foundation: {} ({})",
            self.name,
            if self.hardware {
                "donanım"
            } else {
                "yazılım"
            }
        )
    }

    fn encode(&mut self, f: &RawFrame, force_keyframe: bool) -> Result<Option<Encoded>> {
        if force_keyframe && let Some(api) = &self.codec_api {
            let _ =
                unsafe { api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32)) };
        }
        let sample = self.input_sample(f)?;
        match self.events.clone() {
            Some(events) => self.encode_async(&events, &sample),
            None => self.encode_sync(&sample),
        }
    }
}

impl Drop for MfEncoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            let _ = self.activate.ShutdownObject();
        }
    }
}

fn enumerate(flags: MFT_ENUM_FLAG) -> Result<Vec<IMFActivate>> {
    let input = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_NV12,
    };
    let output = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_H264,
    };
    unsafe {
        let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            flags,
            Some(&input),
            Some(&output),
            &mut list,
            &mut count,
        )?;
        if list.is_null() {
            return Ok(Vec::new());
        }
        let found = std::slice::from_raw_parts_mut(list, count as usize)
            .iter_mut()
            .filter_map(Option::take)
            .collect();
        CoTaskMemFree(Some(list as *const _));
        Ok(found)
    }
}

fn friendly_name(activate: &IMFActivate) -> Option<String> {
    unsafe {
        let mut s = PWSTR::null();
        let mut len = 0;
        activate
            .GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut s, &mut len)
            .ok()?;
        let name = s.to_string().ok();
        CoTaskMemFree(Some(s.0 as *const _));
        name
    }
}

/// Does an Annex-B buffer contain a NAL unit of this type (7 = SPS)?
fn has_nal_type(data: &[u8], nal_type: u8) -> bool {
    data.windows(4)
        .any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == nal_type)
}
