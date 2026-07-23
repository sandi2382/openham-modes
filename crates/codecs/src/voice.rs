//! Voice codec implementations.
//!
//! [`Codec2Voice`] wraps the pure-Rust [`codec2`] crate (the low-bitrate speech
//! codec used by FreeDV for amateur-radio digital voice). It compresses 8 kHz
//! mono speech to 1200–3200 bps, which the framing + modem layers then carry like
//! any other payload.

use crate::{CodecError, Result};
use codec2::{Codec2, Codec2Mode};

/// Generic voice codec trait
pub trait VoiceCodec {
    /// Encode audio samples to compressed data
    fn encode(&mut self, samples: &[f32]) -> Result<Vec<u8>>;
    
    /// Decode compressed data to audio samples
    fn decode(&mut self, data: &[u8]) -> Result<Vec<f32>>;
    
    /// Get codec bit rate
    fn bit_rate(&self) -> u32;
    
    /// Get sample rate
    fn sample_rate(&self) -> u32;
    
    /// Reset codec state
    fn reset(&mut self);
}

/// Codec2 low-bitrate speech codec (the FreeDV ham-radio voice codec).
///
/// Operates on 8 kHz mono audio. A codec-2 object carries inter-frame state, so
/// each `encode`/`decode` call runs a fresh instance over the whole message —
/// encoding and decoding happen on opposite ends of a link, never interleaved on
/// one object.
pub struct Codec2Voice {
    mode: Codec2Mode,
}

impl Codec2Voice {
    /// Create a Codec2 voice codec at the given mode.
    pub fn new(mode: Codec2Mode) -> Self {
        Self { mode }
    }

    /// 3200 bps — the highest quality / rate.
    pub fn mode_3200() -> Self {
        Self::new(Codec2Mode::MODE_3200)
    }

    /// 1600 bps — a robust low rate suited to narrow HF channels.
    pub fn mode_1600() -> Self {
        Self::new(Codec2Mode::MODE_1600)
    }

    /// Bytes per encoded frame for this mode.
    fn bytes_per_frame(&self) -> usize {
        let c2 = Codec2::new(self.mode);
        c2.bits_per_frame().div_ceil(8)
    }
}

impl VoiceCodec for Codec2Voice {
    fn encode(&mut self, samples: &[f32]) -> Result<Vec<u8>> {
        let mut c2 = Codec2::new(self.mode);
        let spf = c2.samples_per_frame();
        let bpf = c2.bits_per_frame().div_ceil(8);

        // f32 [-1,1] -> i16 PCM.
        let pcm: Vec<i16> = samples
            .iter()
            .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0) as i16)
            .collect();

        let mut out = Vec::with_capacity(pcm.len().div_ceil(spf) * bpf);
        let mut packed = vec![0u8; bpf];
        for chunk in pcm.chunks(spf) {
            // Pad the final short frame with silence.
            let mut frame = vec![0i16; spf];
            frame[..chunk.len()].copy_from_slice(chunk);
            c2.encode(&mut packed, &frame);
            out.extend_from_slice(&packed);
        }
        Ok(out)
    }

    fn decode(&mut self, data: &[u8]) -> Result<Vec<f32>> {
        let mut c2 = Codec2::new(self.mode);
        let spf = c2.samples_per_frame();
        let bpf = c2.bits_per_frame().div_ceil(8);
        if bpf == 0 || data.len() % bpf != 0 {
            return Err(CodecError::DecodingFailed {
                msg: format!("Codec2 data length {} is not a multiple of {bpf}", data.len()),
            });
        }

        let mut out = Vec::with_capacity(data.len() / bpf * spf);
        let mut speech = vec![0i16; spf];
        for chunk in data.chunks(bpf) {
            c2.decode(&mut speech, chunk);
            out.extend(speech.iter().map(|&s| s as f32 / 32767.0));
        }
        Ok(out)
    }

    fn bit_rate(&self) -> u32 {
        let c2 = Codec2::new(self.mode);
        // bits per frame over the frame duration (samples / 8 kHz).
        let frame_secs = c2.samples_per_frame() as f64 / 8000.0;
        (c2.bits_per_frame() as f64 / frame_secs).round() as u32
    }

    fn sample_rate(&self) -> u32 {
        8000
    }

    fn reset(&mut self) {
        // A fresh Codec2 is created per call, so there is no state to reset here.
    }
}

/// Simple PCM codec (no compression)
pub struct PcmCodec {
    sample_rate: u32,
}

impl PcmCodec {
    /// Create a new PCM codec
    pub fn new(sample_rate: u32) -> Self {
        Self { sample_rate }
    }
}

impl VoiceCodec for PcmCodec {
    fn encode(&mut self, samples: &[f32]) -> Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        
        for &sample in samples {
            let pcm_sample = (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
            bytes.extend_from_slice(&pcm_sample.to_le_bytes());
        }
        
        Ok(bytes)
    }
    
    fn decode(&mut self, data: &[u8]) -> Result<Vec<f32>> {
        if data.len() % 2 != 0 {
            return Err(CodecError::DecodingFailed {
                msg: "PCM data length must be even".to_string(),
            });
        }
        
        let mut samples = Vec::with_capacity(data.len() / 2);
        
        for chunk in data.chunks_exact(2) {
            let pcm_sample = i16::from_le_bytes([chunk[0], chunk[1]]);
            let float_sample = pcm_sample as f32 / 32767.0;
            samples.push(float_sample);
        }
        
        Ok(samples)
    }
    
    fn bit_rate(&self) -> u32 {
        self.sample_rate * 16 // 16 bits per sample
    }
    
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
    
    fn reset(&mut self) {
        // PCM is stateless
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codec2_compresses_and_round_trips() {
        // A 300 Hz tone at 8 kHz (a voiced-speech-like signal).
        let n = 8000; // 1 second
        let samples: Vec<f32> = (0..n)
            .map(|i| 0.5 * (2.0 * std::f32::consts::PI * 300.0 * i as f32 / 8000.0).sin())
            .collect();

        let mut codec = Codec2Voice::mode_3200();
        let encoded = codec.encode(&samples).unwrap();

        // Compression: 3200 bps over 1 s ≈ 400 bytes, far below the 16 kB of PCM.
        assert!(encoded.len() < samples.len(), "codec2 must compress");
        assert!(encoded.len() > 0);
        assert_eq!(codec.bit_rate(), 3200);
        assert_eq!(codec.sample_rate(), 8000);

        // Lossy but structure-preserving: decodes to whole frames of audio, the
        // output is non-silent, and encoding is deterministic.
        let decoded = codec.decode(&encoded).unwrap();
        assert!(!decoded.is_empty());
        let energy: f32 = decoded.iter().map(|s| s * s).sum();
        assert!(energy > 1.0, "decoded speech should not be silent");
        assert_eq!(encoded, Codec2Voice::mode_3200().encode(&samples).unwrap());
    }

    #[test]
    fn test_pcm_codec() {
        let mut codec = PcmCodec::new(8000);
        let samples = vec![0.5, -0.3, 0.8, -1.0, 1.0];
        
        let encoded = codec.encode(&samples).unwrap();
        let decoded = codec.decode(&encoded).unwrap();
        
        assert_eq!(samples.len(), decoded.len());
        
        // Check that values are approximately equal (within PCM quantization error)
        for (original, recovered) in samples.iter().zip(decoded.iter()) {
            assert!((original - recovered).abs() < 0.001);
        }
    }
}