//! End-to-end digital voice: Codec2 speech over the real modem + framing.
//!
//! Speech -> Codec2 encode -> frame (preamble + sync) -> BPSK modulate -> mono-WAV
//! channel -> demodulate -> acquire frame -> Codec2 decode -> speech. The modem
//! carries the compressed bytes losslessly, so the recovered audio is identical to
//! what Codec2 alone reconstructs — the transport adds no further loss.

use openham_codecs::voice::{Codec2Voice, VoiceCodec};
use openham_core::buffer::Complex;
use openham_frame::frame::{frame_flags, frame_types, Frame};
use openham_frame::framing::{add_preamble_sync, bytes_to_bits, Acquisition};
use openham_modem::bpsk::{BpskDemodulator, BpskModulator};
use openham_modem::common::{Demodulator, ModulationConfig, Modulator};

fn cfg() -> ModulationConfig {
    ModulationConfig::new(48_000.0, 125.0, 1_500.0).unwrap()
}

#[test]
fn codec2_voice_over_bpsk() {
    // ~0.5 s of voiced-speech-like audio at 8 kHz.
    let speech: Vec<f32> = (0..4000)
        .map(|i| {
            let t = i as f32 / 8000.0;
            0.4 * (2.0 * std::f32::consts::PI * 220.0 * t).sin()
                + 0.2 * (2.0 * std::f32::consts::PI * 440.0 * t).sin()
        })
        .collect();

    // Encode to Codec2 and reconstruct the reference (what the codec alone yields).
    let mut enc = Codec2Voice::mode_3200();
    let voice_bytes = enc.encode(&speech).unwrap();
    let reference_audio = Codec2Voice::mode_3200().decode(&voice_bytes).unwrap();

    // Transmit the compressed voice as a frame over BPSK.
    let frame = Frame::new(frame_types::DATA, 1, voice_bytes.clone(), frame_flags::NONE);
    let framed = add_preamble_sync(&frame.to_bytes());
    let mut modu = BpskModulator::new(cfg()).unwrap();
    let mut sig = Vec::new();
    modu.modulate(&framed, &mut sig).unwrap();
    let rx: Vec<Complex> = sig.iter().map(|s| Complex::new(s.real, 0.0)).collect();

    // Receive: demodulate, acquire the frame, and decode the voice.
    let mut demod = BpskDemodulator::new(cfg()).unwrap();
    let mut bytes = Vec::new();
    demod.demodulate(&rx, &mut bytes).unwrap();
    let frames = Acquisition::new().find_frames(&bytes_to_bits(&bytes));
    let recovered = frames
        .iter()
        .find(|f| f.payload == voice_bytes)
        .expect("voice frame should be recovered intact");

    // The transport is lossless: the recovered compressed bytes are identical, so
    // the receiver reconstructs exactly what Codec2 alone would (the codec's own
    // decoder randomizes unvoiced phase, so the samples are not bit-identical, but
    // they decode from the same bits — same length, real audio).
    assert_eq!(recovered.payload, voice_bytes, "modem must carry the codec2 bytes losslessly");
    let recovered_audio = Codec2Voice::mode_3200().decode(&recovered.payload).unwrap();
    assert_eq!(recovered_audio.len(), reference_audio.len());
    let energy: f32 = recovered_audio.iter().map(|s| s * s).sum();
    assert!(energy > 1.0, "recovered voice should be real audio, not silence");
}
