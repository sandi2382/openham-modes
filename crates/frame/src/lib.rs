//! OpenHam Frame - Framing, FEC, and error correction
//!
//! This crate provides framing protocols, forward error correction (FEC),
//! and interleaving for reliable digital communications.

pub mod frame;
pub mod framing;
pub mod fec;
pub mod ldpc;
pub mod interleave;
pub mod multimedia;
pub mod error;

pub use error::{FrameError, Result};

/// Re-export commonly used types
pub mod prelude {
    pub use crate::{
        frame::{Frame, FrameBuilder, FrameHeader},
        framing::{add_preamble_sync, bits_to_bytes, bytes_to_bits, Acquisition, PREAMBLE, SYNC_WORD},
        fec::{rs_decode, rs_encode, FecEncoder, FecDecoder, ReedSolomon, Convolutional, DEFAULT_ECC},
        ldpc::{ldpc_decode_hard, ldpc_decode_soft, ldpc_encode, ldpc_encoded_len, LDPCCode},
        interleave::{Interleaver, BlockInterleaver, ConvolutionalInterleaver},
        multimedia::{
            MultimediaHeader, MultimediaFrame, MediaType, CompressionType,
            FrameSplitter, FrameAssembler, TransmissionFrame,
        },
        error::{FrameError, Result},
    };
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_works() {
        let result = 2 + 2;
        assert_eq!(result, 4);
    }
}