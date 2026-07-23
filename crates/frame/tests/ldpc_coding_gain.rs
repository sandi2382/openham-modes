//! Measured coding gain of the soft-decision LDPC code over uncoded BPSK.
//!
//! This is the proof that the FEC foundation buys real dB: at a given Eb/N0 the
//! LDPC-coded link decodes with far fewer errors than an uncoded one, *despite*
//! paying the rate-1/2 penalty (its coded symbols see 3 dB more noise). The
//! comparison is done over an ideal antipodal BPSK channel (±1 symbols + AWGN),
//! which isolates the code's gain from any passband-modem effects.
//!
//! Print the full sweep with:
//!   cargo test -p openham-frame --test ldpc_coding_gain -- --nocapture

use openham_frame::ldpc::{ldpc_decode_soft, ldpc_encode, DEFAULT_CODE, LDPCCode};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use rand_distr::{Distribution, StandardNormal};

/// Uncoded BPSK BER at an Eb/N0 (dB): map bits to ±1, add AWGN, hard-slice.
fn uncoded_ber(ebn0_db: f64, nbits: usize, rng: &mut StdRng) -> f64 {
    let ebn0 = 10f64.powf(ebn0_db / 10.0);
    let sigma = (1.0 / (2.0 * ebn0)).sqrt(); // Es = Eb = 1
    let mut errors = 0usize;
    for _ in 0..nbits {
        let bit: u8 = rng.gen_range(0..2);
        let sym = if bit == 0 { 1.0 } else { -1.0 };
        let noise: f64 = StandardNormal.sample(rng);
        let r = sym + sigma * noise;
        let decided = if r > 0.0 { 0 } else { 1 };
        if decided != bit {
            errors += 1;
        }
    }
    errors as f64 / nbits as f64
}

/// LDPC-coded BER at an Eb/N0 (dB): encode random data, map coded bits to ±1,
/// add AWGN (scaled for the rate penalty), soft-decode, count info-bit errors.
fn coded_ber(ebn0_db: f64, code: LDPCCode, nblocks: usize, rng: &mut StdRng) -> f64 {
    let kbytes = code.k() / 8;
    let rate = code.k() as f64 / code.n() as f64;
    let ebn0 = 10f64.powf(ebn0_db / 10.0);
    // Es = rate * Eb (energy per info bit spread over 1/rate coded symbols).
    let sigma = (1.0 / (2.0 * rate * ebn0)).sqrt();

    let mut info_bits = 0usize;
    let mut errors = 0usize;
    for _ in 0..nblocks {
        // One code block's worth of data (minus the 4-byte length prefix so the
        // whole message is a single block).
        let data: Vec<u8> = (0..kbytes - 4).map(|_| rng.gen()).collect();
        let coded = ldpc_encode(&data, code);

        // BPSK map + AWGN + LLRs (positive => more likely 0).
        let llrs: Vec<f32> = coded
            .iter()
            .flat_map(|b| {
                (0..8).rev().map(move |i| (b >> i) & 1).collect::<Vec<u8>>()
            })
            .map(|bit| {
                let sym = if bit == 0 { 1.0 } else { -1.0 };
                let noise: f64 = StandardNormal.sample(rng);
                (sym + sigma * noise) as f32
            })
            .collect();

        let decoded = ldpc_decode_soft(&llrs, code).unwrap_or_default();
        for (a, b) in data.iter().zip(decoded.iter()) {
            errors += (a ^ b).count_ones() as usize;
        }
        // Count missing bytes as fully wrong if the decode was truncated.
        if decoded.len() < data.len() {
            errors += (data.len() - decoded.len()) * 8;
        }
        info_bits += data.len() * 8;
    }
    errors as f64 / info_bits as f64
}

#[test]
fn ldpc_beats_uncoded_bpsk() {
    let mut rng = StdRng::seed_from_u64(0xFEC5);
    let code = DEFAULT_CODE; // TC512, rate 1/2

    println!("\nEb/N0(dB) |  uncoded BER |  LDPC BER");
    println!("----------+--------------+-----------");
    let mut coded_at_3db = 1.0;
    let mut uncoded_at_3db = 0.0;
    for &ebn0 in &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0] {
        let unc = uncoded_ber(ebn0, 200_000, &mut rng);
        let cod = coded_ber(ebn0, code, 200, &mut rng);
        println!("  {ebn0:>5.1}   |  {unc:>10.2e}  | {cod:>9.2e}");
        if (ebn0 - 3.0).abs() < 1e-9 {
            coded_at_3db = cod;
            uncoded_at_3db = unc;
        }
    }

    // At 3 dB Eb/N0 the uncoded link has a substantial BER while the coded link
    // is at least ~30x better — a clear, real coding gain despite the rate
    // penalty. (Uncoded BPSK BER at 3 dB ≈ 2.3e-2.)
    assert!(
        uncoded_at_3db > 1e-2,
        "sanity: uncoded BER at 3 dB should be ~2e-2, got {uncoded_at_3db:.2e}"
    );
    assert!(
        coded_at_3db < uncoded_at_3db / 30.0,
        "LDPC should be >=30x better than uncoded at 3 dB (uncoded {uncoded_at_3db:.2e}, coded {coded_at_3db:.2e})"
    );
}
