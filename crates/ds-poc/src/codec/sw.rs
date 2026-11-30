use anyhow::{Context, Result};
use openh264::OpenH264API;
use openh264::encoder::{
    BitRate, Complexity, Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod,
    RateControlMode, UsageType,
};
use openh264::formats::{RgbaSliceU8, YUVBuffer};

use super::{Encoded, Params, VideoEncoder};
use crate::source::RawFrame;

pub struct Openh264 {
    enc: Encoder,
    yuv: YUVBuffer,
}

impl Openh264 {
    pub fn new(p: Params) -> Result<Self> {
        let config = EncoderConfig::new()
            .usage_type(UsageType::ScreenContentRealTime)
            .rate_control_mode(RateControlMode::Bitrate)
            .bitrate(BitRate::from_bps(p.bitrate_bps))
            .max_frame_rate(FrameRate::from_hz(p.fps as f32))
            // Lets the encoder drop a frame instead of overshooting the bitrate
            // (a dropped frame is better than a queued, late one).
            .skip_frames(true)
            .complexity(Complexity::Low)
            .adaptive_quantization(false) // not supported for screen content
            .background_detection(false)
            // No periodic I-frames (they cause latency spikes); the receiver
            // asks for one when it joins or loses a frame.
            .intra_frame_period(IntraFramePeriod::from_num_frames(u32::MAX));
        let enc = Encoder::with_api_config(OpenH264API::from_source(), config)
            .context("openh264 kodlayıcı açılamadı")?;
        Ok(Self {
            enc,
            yuv: YUVBuffer::new(p.width, p.height),
        })
    }
}

impl VideoEncoder for Openh264 {
    fn name(&self) -> String {
        "openh264 (yazılım)".into()
    }

    fn encode(&mut self, f: &RawFrame, force_keyframe: bool) -> Result<Option<Encoded>> {
        self.yuv
            .read_rgba8(RgbaSliceU8::new(&f.rgba, (f.width, f.height)));
        if force_keyframe {
            self.enc.force_intra_frame();
        }
        let bs = self.enc.encode(&self.yuv)?;
        let keyframe = matches!(bs.frame_type(), FrameType::IDR | FrameType::I);
        let data = bs.to_vec();
        Ok((!data.is_empty()).then_some(Encoded { data, keyframe }))
    }
}
