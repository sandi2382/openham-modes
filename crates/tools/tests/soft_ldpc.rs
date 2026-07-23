//! End-to-end soft-decision LDPC over the real BPSK passband channel.
//!
//! Bridges the LDPC coding-gain result (measured on an ideal ±1 channel) to the
//! actual modem: LDPC-encode a message, modulate it with the real `BpskModulator`,
//! push it through the mono-WAV AWGN channel, recover **soft** per-bit values from
//! the `BpskDemodulator`, and soft-decode with LDPC. At a channel SNR where the
//! uncoded hard-decision bit stream has too many errors to form a valid frame, the
//! soft-LDPC path still recovers the message.
//!
//! Print the sweep with:
//!   cargo test -p openham-tools --test soft_ldpc -- --nocapture

use openham_core::buffer::Complex;
use openham_core::channel::add_awgn_real_snr;
use openham_frame::ldpc::{ldpc_decode_soft, ldpc_encode, DEFAULT_CODE};
use openham_modem::bpsk::{BpskDemodulator, BpskModulator};
use openham_modem::common::{Modulator, ModulationConfig};
use rand::rngs::StdRng;
use rand::SeedableRng;

fn cfg() -> ModulationConfig {
    ModulationConfig::new(48_000.0, 125.0, 1_500.0).unwrap()
}

/// Modulate coded bytes to BPSK, add AWGN at `snr_db`, return the noisy samples.
fn transmit(coded: &[u8], snr_db: f64, seed: u64) -> Vec<Complex> {
    let mut modu = BpskModulator::new(cfg()).unwrap();
    let mut sig = Vec::new();
    modu.modulate(coded, &mut sig).unwrap();
    // A little trailing dead air so the matched filter resolves the last symbol.
    let sps = 48_000 / 125;
    sig.extend(std::iter::repeat(Complex::new(0.0, 0.0)).take(sps * 2));
    // mono-WAV channel: only the real part survives.
    let mut rx: Vec<Complex> = sig.iter().map(|s| Complex::new(s.real, 0.0)).collect();
    let mut rng = StdRng::seed_from_u64(seed);
    add_awgn_real_snr(&mut rx, snr_db, &mut rng);
    rx
}

/// Try to soft-decode the message, resolving the BPSK 180° ambiguity by trying
/// both LLR polarities.
fn soft_decode(soft: &[f32], nbits: usize, msg_len: usize) -> Option<Vec<u8>> {
    if soft.len() < nbits {
        return None;
    }
    // Demod convention: positive projection => bit 1. LDPC convention: positive
    // LLR => bit 0. So LLR = -soft. Try both polarities for the phase ambiguity.
    let base: Vec<f32> = soft[..nbits].iter().map(|s| -s).collect();
    for polarity in [1.0f32, -1.0] {
        let llrs: Vec<f32> = base.iter().map(|l| l * polarity).collect();
        if let Ok(msg) = ldpc_decode_soft(&llrs, DEFAULT_CODE) {
            if msg.len() == msg_len {
                return Some(msg);
            }
        }
    }
    None
}

/// Hard-decision bit-error rate of the recovered bits vs the transmitted coded
/// bits (resolving global inversion). Shows how corrupt the uncoded stream is.
fn hard_ber(coded: &[u8], hard_bits: &[u8], nbits: usize) -> f64 {
    if hard_bits.len() < nbits {
        return 0.5;
    }
    let tx_bits: Vec<u8> = coded
        .iter()
        .flat_map(|b| (0..8).rev().map(move |i| (b >> i) & 1))
        .collect();
    let errs = |invert: u8| {
        tx_bits
            .iter()
            .zip(&hard_bits[..nbits])
            .filter(|(a, b)| **a != (**b ^ invert))
            .count()
    };
    errs(0).min(errs(1)) as f64 / nbits as f64
}

#[test]
fn soft_ldpc_recovers_below_hard_decision() {
    let msg = b"CQ CQ DE S56SPZ OHM WEAK-SIGNAL TEST 73".to_vec();
    let coded = ldpc_encode(&msg, DEFAULT_CODE);
    let nbits = coded.len() * 8;

    // At 125 baud / 48 kHz the matched filter already provides ~26 dB of
    // processing gain, so plain BPSK decodes far below 0 dB channel SNR. The
    // interesting region — where hard decision starts to fail and soft LDPC
    // extends the reach — is well into negative SNR.
    println!("\nSNR(dB) | hard BER | soft-LDPC");
    println!("--------+----------+----------");
    let mut best_soft_snr: Option<f64> = None;
    for &snr in &[-14.0, -16.0, -18.0, -20.0, -22.0, -24.0, -26.0] {
        let rx = transmit(&coded, snr, 0x50F7);
        let demod = BpskDemodulator::new(cfg()).unwrap();
        let (hard, soft, _q) = demod.recover_soft(&rx);
        let ber = hard_ber(&coded, &hard, nbits);
        let ok = soft_decode(&soft, nbits, msg.len()).as_deref() == Some(msg.as_slice());
        println!("  {snr:>4.1}  | {ber:>7.2e} | {}", if ok { "OK" } else { "fail" });
        if ok {
            best_soft_snr = Some(snr);
        }
    }

    // The soft-LDPC path must still decode at a channel SNR where the uncoded
    // hard-decision stream is corrupt enough that a plain frame could not form.
    // At -22 dB the raw bit stream has several percent errors, yet soft LDPC
    // recovers the message intact — decoding well below the noise floor.
    let rx = transmit(&coded, -22.0, 0x50F7);
    let demod = BpskDemodulator::new(cfg()).unwrap();
    let (hard, soft, _q) = demod.recover_soft(&rx);
    let ber = hard_ber(&coded, &hard, nbits);
    let recovered = soft_decode(&soft, nbits, msg.len());
    assert!(
        ber > 1e-2,
        "expected a corrupt uncoded stream at -22 dB (hard BER {ber:.2e})"
    );
    assert_eq!(
        recovered.as_deref(),
        Some(msg.as_slice()),
        "soft-LDPC should recover the message at -22 dB SNR (hard BER {ber:.2e})"
    );
    println!("lowest SNR with a soft-LDPC decode: {best_soft_snr:?} dB");
}
