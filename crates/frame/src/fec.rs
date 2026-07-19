//! Forward Error Correction (FEC) implementations

use crate::{FrameError, Result};
use reed_solomon::{Decoder, Encoder};

/// Parity bytes per Reed-Solomon block. 32 parity bytes corrects up to 16 byte
/// errors per block. Blocks are **shortened** — a block holds only as much data
/// as it needs (up to 255 - ecc bytes), so a short message costs `data + ecc`
/// bytes rather than a full padded 255-byte block.
pub const DEFAULT_ECC: usize = 32;

/// Bytes on the wire for the length-header block: 4-byte length + `ecc` parity.
/// The header uses the same `ecc` as data blocks so it is equally robust — the
/// front of the frame must not become the weakest link, since surviving header
/// corruption is the whole reason for whole-frame FEC.
fn len_block_len(ecc: usize) -> usize {
    4 + ecc
}

/// Exact encoded length (in bytes) that [`rs_encode`] produces for `data_len`
/// input bytes at the given `ecc`. Lets a stream parser skip past a FEC frame
/// without re-deriving the block layout.
pub fn rs_encoded_len(data_len: usize, ecc: usize) -> usize {
    let k = 255 - ecc;
    let nblocks = data_len.div_ceil(k); // 0 when data_len == 0
    len_block_len(ecc) + data_len + ecc * nblocks
}

/// Reed-Solomon encode arbitrary-length data. Layout:
///
/// ```text
/// [ length block: u32 big-endian data length + ecc parity ]   (4 + ecc bytes)
/// [ data block 0 ] [ data block 1 ] ...    each = chunk (<= 255-ecc) + ecc parity
/// ```
///
/// The blocks are shortened (the last data block is only as long as its data),
/// so a short message is not padded up to a full 255-byte block. `ecc` parity
/// bytes per block correct up to `ecc/2` byte errors per block.
pub fn rs_encode(data: &[u8], ecc: usize) -> Vec<u8> {
    let k = 255 - ecc; // max data bytes per block
    let enc = Encoder::new(ecc);
    let mut out = Vec::with_capacity(rs_encoded_len(data.len(), ecc));

    // Length header block (same ecc as data blocks).
    out.extend_from_slice(&enc.encode(&(data.len() as u32).to_be_bytes())[..]);

    // Shortened data blocks: no padding, the last block carries the remainder.
    if !data.is_empty() {
        for chunk in data.chunks(k) {
            out.extend_from_slice(&enc.encode(chunk)[..]); // chunk.len() + ecc
        }
    }
    out
}

/// Reed-Solomon decode and correct. Reads the length header, then consumes only
/// as many (shortened) data blocks as that length needs, so it works on a stream
/// that has trailing bytes after the FEC frame. Returns the recovered original
/// data, or an error if a needed block exceeds the correction capability or the
/// length is implausible.
pub fn rs_decode(data: &[u8], ecc: usize) -> Result<Vec<u8>> {
    let k = 255 - ecc;
    let fail = |m: &str| FrameError::FecDecodingFailed { msg: m.to_string() };
    let hdr_len = len_block_len(ecc);
    if data.len() < hdr_len {
        return Err(fail("Reed-Solomon data too short"));
    }
    let dec = Decoder::new(ecc);

    // Length header block.
    let hdr = dec
        .correct(&data[..hdr_len], None)
        .map_err(|_| fail("uncorrectable Reed-Solomon length header"))?;
    let hd = hdr.data();
    let data_len = u32::from_be_bytes([hd[0], hd[1], hd[2], hd[3]]) as usize;
    // A length larger than the buffer is impossible and guards against overflow.
    if data_len > data.len() {
        return Err(fail("Reed-Solomon length exceeds available data"));
    }
    let nblocks = data_len.div_ceil(k);
    let total = rs_encoded_len(data_len, ecc);
    if total > data.len() {
        return Err(fail("Reed-Solomon: not enough blocks for stated length"));
    }

    // Shortened data blocks.
    let dec = Decoder::new(ecc);
    let mut out = Vec::with_capacity(data_len);
    let mut pos = hdr_len;
    let mut remaining = data_len;
    for _ in 0..nblocks {
        let chunk_len = remaining.min(k);
        let block = &data[pos..pos + chunk_len + ecc];
        let c = dec
            .correct(block, None)
            .map_err(|_| fail("uncorrectable Reed-Solomon block"))?;
        out.extend_from_slice(c.data());
        pos += chunk_len + ecc;
        remaining -= chunk_len;
    }
    Ok(out)
}

/// Generic FEC encoder trait
pub trait FecEncoder {
    /// Encode data with error correction
    fn encode(&mut self, data: &[u8]) -> Result<Vec<u8>>;
    
    /// Get the code rate (k/n where k is data bits, n is total bits)
    fn code_rate(&self) -> f64;
    
    /// Get overhead bytes for given input length
    fn overhead_bytes(&self, input_len: usize) -> usize;
}

/// Generic FEC decoder trait
pub trait FecDecoder {
    /// Decode data and correct errors
    fn decode(&mut self, encoded_data: &[u8]) -> Result<Vec<u8>>;
    
    /// Check if data can be corrected
    fn can_correct(&self, encoded_data: &[u8]) -> bool;
    
    /// Get error statistics from last decode
    fn error_stats(&self) -> ErrorStats;
}

/// Error correction statistics
#[derive(Debug, Clone, Default)]
pub struct ErrorStats {
    pub corrected_errors: usize,
    pub detected_errors: usize,
    pub uncorrectable_errors: usize,
}

/// Reed-Solomon encoder/decoder
pub struct ReedSolomon {
    n: usize, // Total symbols
    k: usize, // Data symbols
    t: usize, // Error correction capability
}

impl ReedSolomon {
    /// Create a new Reed-Solomon codec
    pub fn new(n: usize, k: usize) -> Result<Self> {
        if n <= k {
            return Err(FrameError::InvalidFecParameters {
                msg: format!("Invalid RS parameters: n={}, k={}", n, k),
            });
        }
        
        if n > 255 {
            return Err(FrameError::InvalidFecParameters {
                msg: format!("RS block size too large: {}", n),
            });
        }
        
        let t = (n - k) / 2;
        
        Ok(Self { n, k, t })
    }
    
    /// Create RS(255,223) - commonly used configuration
    pub fn rs_255_223() -> Result<Self> {
        Self::new(255, 223)
    }
    
    /// Create RS(255,239) - higher rate configuration
    pub fn rs_255_239() -> Result<Self> {
        Self::new(255, 239)
    }
}

impl FecEncoder for ReedSolomon {
    fn encode(&mut self, data: &[u8]) -> Result<Vec<u8>> {
        if data.len() > self.k {
            return Err(FrameError::InvalidFecParameters {
                msg: format!("Data too long for RS({},{}): {} bytes", self.n, self.k, data.len()),
            });
        }
        
        // TODO: Implement actual Reed-Solomon encoding
        // For now, return a placeholder that appends parity bytes
        let mut encoded = data.to_vec();
        encoded.resize(self.n, 0); // Pad with zeros as placeholder parity
        
        Ok(encoded)
    }
    
    fn code_rate(&self) -> f64 {
        self.k as f64 / self.n as f64
    }
    
    fn overhead_bytes(&self, input_len: usize) -> usize {
        let blocks = (input_len + self.k - 1) / self.k; // Ceiling division
        blocks * (self.n - self.k)
    }
}

impl FecDecoder for ReedSolomon {
    fn decode(&mut self, encoded_data: &[u8]) -> Result<Vec<u8>> {
        if encoded_data.len() != self.n {
            return Err(FrameError::FecDecodingFailed {
                msg: format!("Invalid RS block size: expected {}, got {}", self.n, encoded_data.len()),
            });
        }
        
        // TODO: Implement actual Reed-Solomon decoding
        // For now, return the first k bytes
        Ok(encoded_data[..self.k].to_vec())
    }
    
    fn can_correct(&self, encoded_data: &[u8]) -> bool {
        // TODO: Implement syndrome calculation
        encoded_data.len() == self.n
    }
    
    fn error_stats(&self) -> ErrorStats {
        // TODO: Return actual error statistics
        ErrorStats::default()
    }
}

/// Convolutional encoder/decoder
pub struct Convolutional {
    constraint_length: usize,
    code_rate: (usize, usize), // (k, n) where k input bits produce n output bits
    polynomials: Vec<u32>,
    state: u32,
}

impl Convolutional {
    /// Create a new convolutional codec
    pub fn new(constraint_length: usize, polynomials: Vec<u32>) -> Result<Self> {
        if constraint_length < 3 || constraint_length > 15 {
            return Err(FrameError::InvalidFecParameters {
                msg: format!("Invalid constraint length: {}", constraint_length),
            });
        }
        
        if polynomials.is_empty() {
            return Err(FrameError::InvalidFecParameters {
                msg: "At least one generator polynomial required".to_string(),
            });
        }
        
        // Rate 1/n where n is number of polynomials
        let code_rate = (1, polynomials.len());
        
        Ok(Self {
            constraint_length,
            code_rate,
            polynomials,
            state: 0,
        })
    }
    
    /// Create rate 1/2, K=7 convolutional code (NASA standard)
    pub fn nasa_standard() -> Result<Self> {
        Self::new(7, vec![0o171, 0o133])
    }
    
    /// Create rate 1/3, K=7 convolutional code
    pub fn rate_1_3_k7() -> Result<Self> {
        Self::new(7, vec![0o171, 0o133, 0o165])
    }
}

impl FecEncoder for Convolutional {
    fn encode(&mut self, data: &[u8]) -> Result<Vec<u8>> {
        let mut encoded = Vec::new();
        
        for &byte in data {
            for bit_pos in (0..8).rev() {
                let input_bit = (byte >> bit_pos) & 1;
                
                // Shift input bit into encoder state
                self.state = (self.state >> 1) | ((input_bit as u32) << (self.constraint_length - 1));
                
                // Generate output bits for each polynomial
                let mut output_byte = 0u8;
                for (i, &poly) in self.polynomials.iter().enumerate() {
                    let output_bit = (self.state & poly).count_ones() & 1;
                    output_byte |= (output_bit as u8) << (7 - i);
                }
                
                encoded.push(output_byte);
            }
        }
        
        // Add tail bits to flush encoder
        for _ in 0..(self.constraint_length - 1) {
            self.state >>= 1;
            
            let mut output_byte = 0u8;
            for (i, &poly) in self.polynomials.iter().enumerate() {
                let output_bit = (self.state & poly).count_ones() & 1;
                output_byte |= (output_bit as u8) << (7 - i);
            }
            
            encoded.push(output_byte);
        }
        
        Ok(encoded)
    }
    
    fn code_rate(&self) -> f64 {
        self.code_rate.0 as f64 / self.code_rate.1 as f64
    }
    
    fn overhead_bytes(&self, input_len: usize) -> usize {
        let input_bits = input_len * 8;
        let output_bits = input_bits * self.code_rate.1 / self.code_rate.0;
        let tail_bits = (self.constraint_length - 1) * self.code_rate.1;
        (output_bits + tail_bits + 7) / 8 // Convert to bytes
    }
}

impl FecDecoder for Convolutional {
    fn decode(&mut self, encoded_data: &[u8]) -> Result<Vec<u8>> {
        // TODO: Implement Viterbi decoding algorithm
        // For now, return a placeholder that takes every nth bit
        let rate_ratio = self.code_rate.1 / self.code_rate.0;
        let decoded_len = encoded_data.len() / rate_ratio;
        let decoded = vec![0u8; decoded_len];
        
        Ok(decoded)
    }
    
    fn can_correct(&self, _encoded_data: &[u8]) -> bool {
        // Convolutional codes can always attempt correction
        true
    }
    
    fn error_stats(&self) -> ErrorStats {
        // TODO: Return actual Viterbi decoder statistics
        ErrorStats::default()
    }
}

/// Simple parity check encoder/decoder
pub struct ParityCheck {
    even_parity: bool,
}

impl ParityCheck {
    /// Create a new parity check codec
    pub fn new(even_parity: bool) -> Self {
        Self { even_parity }
    }
    
    /// Calculate parity bit for data
    fn calculate_parity(&self, data: &[u8]) -> u8 {
        let mut parity = 0u8;
        for &byte in data {
            parity ^= byte.count_ones() as u8;
        }
        
        if self.even_parity {
            parity & 1
        } else {
            (parity & 1) ^ 1
        }
    }
}

impl FecEncoder for ParityCheck {
    fn encode(&mut self, data: &[u8]) -> Result<Vec<u8>> {
        let mut encoded = data.to_vec();
        let parity = self.calculate_parity(data);
        encoded.push(parity);
        Ok(encoded)
    }
    
    fn code_rate(&self) -> f64 {
        // Parity check adds 1 byte overhead
        // For n bytes input, we get n+1 bytes output
        // Code rate = n/(n+1), but we'll use a typical block size
        255.0 / 256.0 // Typical RS(255,254) rate
    }
    
    fn overhead_bytes(&self, _input_len: usize) -> usize {
        1 // Always one parity byte
    }
}

impl FecDecoder for ParityCheck {
    fn decode(&mut self, encoded_data: &[u8]) -> Result<Vec<u8>> {
        if encoded_data.is_empty() {
            return Err(FrameError::FecDecodingFailed {
                msg: "Empty encoded data".to_string(),
            });
        }
        
        let data = &encoded_data[..encoded_data.len() - 1];
        let received_parity = encoded_data[encoded_data.len() - 1];
        let calculated_parity = self.calculate_parity(data);
        
        if received_parity != calculated_parity {
            return Err(FrameError::FecDecodingFailed {
                msg: "Parity check failed".to_string(),
            });
        }
        
        Ok(data.to_vec())
    }
    
    fn can_correct(&self, encoded_data: &[u8]) -> bool {
        if encoded_data.is_empty() {
            return false;
        }
        
        let data = &encoded_data[..encoded_data.len() - 1];
        let received_parity = encoded_data[encoded_data.len() - 1];
        let calculated_parity = self.calculate_parity(data);
        
        received_parity == calculated_parity
    }
    
    fn error_stats(&self) -> ErrorStats {
        ErrorStats::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_reed_solomon_creation() {
        let rs = ReedSolomon::new(255, 223).unwrap();
        assert_eq!(rs.n, 255);
        assert_eq!(rs.k, 223);
        assert_eq!(rs.t, 16);
    }

    #[test]
    fn test_convolutional_creation() {
        let conv = Convolutional::nasa_standard().unwrap();
        assert_eq!(conv.constraint_length, 7);
        assert_eq!(conv.code_rate, (1, 2));
    }

    #[test]
    fn test_parity_check() {
        let mut parity = ParityCheck::new(true);
        let data = b"Hello";
        
        let encoded = parity.encode(data).unwrap();
        assert_eq!(encoded.len(), data.len() + 1);
        
        let decoded = parity.decode(&encoded).unwrap();
        assert_eq!(decoded, data);
    }

    #[test]
    fn test_parity_check_error_detection() {
        let mut parity = ParityCheck::new(true);
        let data = b"Hello";
        
        let mut encoded = parity.encode(data).unwrap();
        encoded[0] ^= 0x01; // Introduce error

        let result = parity.decode(&encoded);
        assert!(result.is_err());
    }

    #[test]
    fn rs_round_trip_clean() {
        for len in [0usize, 1, 10, 222, 223, 224, 500, 1000] {
            let data: Vec<u8> = (0..len).map(|i| (i * 31 + 7) as u8).collect();
            let encoded = rs_encode(&data, DEFAULT_ECC);
            assert_eq!(rs_decode(&encoded, DEFAULT_ECC).unwrap(), data);
        }
    }

    #[test]
    fn rs_corrects_byte_errors() {
        let data: Vec<u8> = (0..300u16).map(|i| i as u8).collect();
        let mut encoded = rs_encode(&data, DEFAULT_ECC);
        // Walk the shortened data blocks (after the length header) and corrupt up
        // to 16 bytes each — exactly the per-block correction limit.
        let ecc = DEFAULT_ECC;
        let k = 255 - ecc;
        let mut pos = 4 + ecc; // past the length header
        let mut remaining = data.len();
        let mut b = 0usize;
        while remaining > 0 {
            let chunk_len = remaining.min(k);
            let block_len = chunk_len + ecc;
            for j in 0..16.min(block_len) {
                let idx = pos + (j * 13 + b) % block_len;
                encoded[idx] ^= 0xA5;
            }
            pos += block_len;
            remaining -= chunk_len;
            b += 1;
        }
        assert_eq!(rs_decode(&encoded, DEFAULT_ECC).unwrap(), data);
    }

    #[test]
    fn rs_reports_uncorrectable() {
        let data: Vec<u8> = (0..100u16).map(|i| i as u8).collect();
        let mut encoded = rs_encode(&data, DEFAULT_ECC);
        // Corrupt more than ecc/2 bytes in the first DATA block -> uncorrectable.
        let data_block = 4 + DEFAULT_ECC; // offset past the length header
        for j in 0..20 {
            encoded[data_block + j] ^= 0xFF;
        }
        assert!(rs_decode(&encoded, DEFAULT_ECC).is_err());
    }

    #[test]
    fn rs_short_message_low_overhead() {
        // A short message must not be padded up to a full 255-byte block.
        let data: Vec<u8> = (0..40).map(|i| i as u8).collect();
        let encoded = rs_encode(&data, DEFAULT_ECC);
        assert_eq!(encoded.len(), rs_encoded_len(data.len(), DEFAULT_ECC));
        // header(4+32) + 40 data + 32 parity = 108 bytes, far below the old 255.
        assert_eq!(encoded.len(), (4 + DEFAULT_ECC) + 40 + DEFAULT_ECC);
        assert!(encoded.len() < 255);
        assert_eq!(rs_decode(&encoded, DEFAULT_ECC).unwrap(), data);
    }
}