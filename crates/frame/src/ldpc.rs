//! Soft-decision LDPC forward error correction.
//!
//! Unlike the Reed-Solomon code in [`crate::fec`] (which corrects *byte bursts*
//! but gives little coding gain against additive white Gaussian noise), an LDPC
//! code decoded with soft information provides several dB of real coding gain —
//! it is what lets a decode succeed at a lower SNR. This wraps the vetted
//! [`labrador_ldpc`] crate (the CCSDS TC/TM codes used on amateur satellites).
//!
//! The soft path is the point: [`ldpc_decode_soft`] takes per-bit log-likelihood
//! ratios from the demodulator, not hard bits. A hard-input helper
//! ([`ldpc_decode_hard`]) is provided for completeness.

use crate::{FrameError, Result};
pub use labrador_ldpc::LDPCCode;

/// Default LDPC code: CCSDS TC512, rate 1/2 — k = 256 data bits (32 bytes) per
/// block, encoded to n = 512 coded bits (64 bytes). A good balance of block
/// length (coding gain) and latency for text-sized messages.
pub const DEFAULT_CODE: LDPCCode = LDPCCode::TC512;

/// Max min-sum decoder iterations. The decoder usually converges in far fewer;
/// this bounds the worst case.
const MAX_ITERS: usize = 50;

fn fail(m: &str) -> FrameError {
    FrameError::FecDecodingFailed { msg: m.to_string() }
}

/// Coded length (bytes) that [`ldpc_encode`] produces for `data_len` input bytes.
/// Lets a stream parser skip past an LDPC frame without re-deriving the layout.
pub fn ldpc_encoded_len(data_len: usize, code: LDPCCode) -> usize {
    let kbytes = code.k() / 8;
    let nbytes = code.n() / 8;
    let framed = 4 + data_len; // 4-byte length prefix + data
    let nblocks = framed.div_ceil(kbytes).max(1);
    nblocks * nbytes
}

/// LDPC-encode arbitrary-length `data`. A 4-byte big-endian length prefix lets
/// the decoder recover the exact original after removing block padding. The
/// prefixed data is tiled into k/8-byte blocks (the last block zero-padded) and
/// each block is encoded to n/8 codeword bytes.
pub fn ldpc_encode(data: &[u8], code: LDPCCode) -> Vec<u8> {
    let kbytes = code.k() / 8;
    let nbytes = code.n() / 8;

    let mut framed = Vec::with_capacity(4 + data.len());
    framed.extend_from_slice(&(data.len() as u32).to_be_bytes());
    framed.extend_from_slice(data);
    let pad = (kbytes - framed.len() % kbytes) % kbytes;
    framed.resize(framed.len() + pad, 0);
    if framed.is_empty() {
        framed.resize(kbytes, 0); // always at least one block
    }

    let mut out = Vec::with_capacity(framed.len() / kbytes * nbytes);
    let mut codeword = vec![0u8; nbytes];
    for chunk in framed.chunks(kbytes) {
        code.copy_encode(chunk, &mut codeword);
        out.extend_from_slice(&codeword);
    }
    out
}

/// Soft-decision decode. `llrs` holds one log-likelihood ratio per coded bit —
/// **positive means more likely a 0 bit** (the convention `labrador_ldpc` uses),
/// `n` LLRs per block, concatenated. Returns the recovered original data.
///
/// The min-sum decoder is invariant to a linear scaling of the LLRs, so the
/// caller may pass the raw matched-filter soft output without knowing the noise
/// level.
pub fn ldpc_decode_soft(llrs: &[f32], code: LDPCCode) -> Result<Vec<u8>> {
    let n = code.n();
    let kbytes = code.k() / 8;
    if n == 0 || llrs.is_empty() || llrs.len() % n != 0 {
        return Err(fail("LDPC soft input length is not a multiple of n"));
    }
    let nblocks = llrs.len() / n;

    let mut working = vec![0f32; code.decode_ms_working_len()];
    let mut working_u8 = vec![0u8; code.decode_ms_working_u8_len()];
    let mut out = vec![0u8; code.output_len()];

    let mut framed = Vec::with_capacity(nblocks * kbytes);
    for b in 0..nblocks {
        let block = &llrs[b * n..(b + 1) * n];
        // Best-effort: the first k/8 output bytes are the decoded message even if
        // the parity checks did not fully converge.
        let _ = code.decode_ms(block, &mut out, &mut working, &mut working_u8, MAX_ITERS);
        framed.extend_from_slice(&out[..kbytes]);
    }
    recover_framed(&framed)
}

/// Soft-decode from the *start* of `llrs`, consuming only as many blocks as the
/// length prefix in the first block requires. Returns the recovered data and the
/// number of coded **bits** consumed, so a stream parser (with trailing bits
/// after the LDPC frame) can advance past it. Mirrors the self-limiting design of
/// [`crate::fec::rs_decode`].
pub fn ldpc_decode_soft_stream(llrs: &[f32], code: LDPCCode) -> Result<(Vec<u8>, usize)> {
    let n = code.n();
    let kbytes = code.k() / 8;
    if n == 0 || llrs.len() < n {
        return Err(fail("LDPC soft stream too short for one block"));
    }
    let mut working = vec![0f32; code.decode_ms_working_len()];
    let mut working_u8 = vec![0u8; code.decode_ms_working_u8_len()];
    let mut out = vec![0u8; code.output_len()];

    // Decode the first block to read the 4-byte length prefix.
    let _ = code.decode_ms(&llrs[..n], &mut out, &mut working, &mut working_u8, MAX_ITERS);
    if kbytes < 4 {
        return Err(fail("LDPC block smaller than length prefix"));
    }
    let mut framed = out[..kbytes].to_vec();
    let data_len = u32::from_be_bytes([framed[0], framed[1], framed[2], framed[3]]) as usize;
    // A length needing more coded bits than we have is implausible (guards
    // against a mis-decoded first block requesting a huge allocation).
    if data_len > llrs.len() / 8 {
        return Err(fail("LDPC length prefix exceeds available soft stream"));
    }
    let nblocks = (4 + data_len).div_ceil(kbytes).max(1);
    if nblocks * n > llrs.len() {
        return Err(fail("LDPC: not enough soft blocks for stated length"));
    }
    for b in 1..nblocks {
        let _ = code.decode_ms(&llrs[b * n..(b + 1) * n], &mut out, &mut working, &mut working_u8, MAX_ITERS);
        framed.extend_from_slice(&out[..kbytes]);
    }
    if 4 + data_len > framed.len() {
        return Err(fail("LDPC length prefix out of range"));
    }
    Ok((framed[4..4 + data_len].to_vec(), nblocks * n))
}

/// Hard-decision decode from received *bytes* (bit-flipping). Lower coding gain
/// than [`ldpc_decode_soft`]; use when only hard bits are available.
pub fn ldpc_decode_hard(coded: &[u8], code: LDPCCode) -> Result<Vec<u8>> {
    let nbytes = code.n() / 8;
    let kbytes = code.k() / 8;
    if nbytes == 0 || coded.is_empty() || coded.len() % nbytes != 0 {
        return Err(fail("LDPC hard input length is not a multiple of n/8"));
    }
    let nblocks = coded.len() / nbytes;

    let mut working = vec![0u8; code.decode_bf_working_len()];
    let mut out = vec![0u8; code.output_len()];

    let mut framed = Vec::with_capacity(nblocks * kbytes);
    for b in 0..nblocks {
        let block = &coded[b * nbytes..(b + 1) * nbytes];
        let _ = code.decode_bf(block, &mut out, &mut working, MAX_ITERS);
        framed.extend_from_slice(&out[..kbytes]);
    }
    recover_framed(&framed)
}

/// Strip the 4-byte length prefix and padding from the reassembled block data.
fn recover_framed(framed: &[u8]) -> Result<Vec<u8>> {
    if framed.len() < 4 {
        return Err(fail("LDPC frame too short for length prefix"));
    }
    let len = u32::from_be_bytes([framed[0], framed[1], framed[2], framed[3]]) as usize;
    if 4 + len > framed.len() {
        return Err(fail("LDPC length prefix exceeds decoded data"));
    }
    Ok(framed[4..4 + len].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ldpc_round_trip_clean_hard() {
        for len in [0usize, 1, 31, 32, 33, 100, 300] {
            let data: Vec<u8> = (0..len).map(|i| (i * 37 + 5) as u8).collect();
            let coded = ldpc_encode(&data, DEFAULT_CODE);
            assert_eq!(coded.len(), ldpc_encoded_len(data.len(), DEFAULT_CODE));
            assert_eq!(ldpc_decode_hard(&coded, DEFAULT_CODE).unwrap(), data);
        }
    }

    #[test]
    fn ldpc_soft_round_trip_clean() {
        // Map coded bits to ideal soft LLRs (0 -> +8, 1 -> -8) and decode.
        let data: Vec<u8> = (0..40).map(|i| (i * 13 + 1) as u8).collect();
        let coded = ldpc_encode(&data, DEFAULT_CODE);
        let llrs: Vec<f32> = coded
            .iter()
            .flat_map(|b| (0..8).rev().map(move |i| if (b >> i) & 1 == 0 { 8.0 } else { -8.0 }))
            .collect();
        assert_eq!(ldpc_decode_soft(&llrs, DEFAULT_CODE).unwrap(), data);
    }

    #[test]
    fn ldpc_soft_stream_self_limits() {
        // Encode, turn into LLRs, append trailing junk; the stream decoder must
        // recover the message and report the exact coded-bit span it consumed.
        let data: Vec<u8> = (0..50).map(|i| (i * 9 + 2) as u8).collect();
        let coded = ldpc_encode(&data, DEFAULT_CODE);
        let mut llrs: Vec<f32> = coded
            .iter()
            .flat_map(|b| (0..8).rev().map(move |i| if (b >> i) & 1 == 0 { 6.0 } else { -6.0 }))
            .collect();
        let coded_bits = llrs.len();
        // Trailing noise-like LLRs (a following transmission or dead air).
        llrs.extend((0..500).map(|i| if i % 2 == 0 { 0.3 } else { -0.3 }));

        let (msg, consumed) = ldpc_decode_soft_stream(&llrs, DEFAULT_CODE).unwrap();
        assert_eq!(msg, data);
        assert_eq!(consumed, coded_bits);
    }

    #[test]
    fn ldpc_soft_corrects_bit_errors() {
        // Flip a fraction of coded bits (hard errors expressed as flipped LLRs);
        // soft min-sum should still recover the message.
        let data: Vec<u8> = (0..32).map(|i| (i * 7) as u8).collect();
        let coded = ldpc_encode(&data, DEFAULT_CODE);
        let mut llrs: Vec<f32> = coded
            .iter()
            .flat_map(|b| (0..8).rev().map(move |i| if (b >> i) & 1 == 0 { 4.0 } else { -4.0 }))
            .collect();
        // Corrupt ~2.5% of the bits by inverting their LLR sign (confident
        // errors — the hard case for a decoder). The Eb/N0 sweep test measures
        // the actual coding-gain threshold; this is a stable regression.
        let flips = llrs.len() / 40;
        for j in 0..flips {
            let idx = (j * 17 + 3) % llrs.len();
            llrs[idx] = -llrs[idx];
        }
        assert_eq!(ldpc_decode_soft(&llrs, DEFAULT_CODE).unwrap(), data);
    }
}
