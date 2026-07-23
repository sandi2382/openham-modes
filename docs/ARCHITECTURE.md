# Architecture Overview

This document describes the modular architecture and the responsibilities of
each component in the OpenHam digital modes library. It reflects the **current,
measured** state of the code, not aspirational claims.

## High-Level Layers

### Audio I/O Layer
- **WAV file I/O**: read and write 48 kHz 16-bit PCM audio files.
- **Live sound-card I/O** (via `cpal`): `tx --play`, continuous `listen`, and
  device enumeration (`listen --list-devices`).

### Core DSP Layer (crates/core)
- **DSP primitives**: FFT, FIR/IIR filtering, sample buffers, resampling.
- **Channel simulation** (`core::channel`): AWGN at a target SNR / Eb-N0 with a
  seedable RNG, carrier frequency and phase offset, and multipath — used to make
  reliability measurable and deterministic in tests.
- **Metrics** (`core::metrics`): BER/FER counting, SNR and Eb-N0 sweeps, and a
  BPSK BER-vs-theory reference.

### Modem Layer (crates/modem)
- **Modulation schemes** — all decode end-to-end (RX + TX):
  - BPSK — coherent, with carrier phase recovery (squaring) and carrier
    **frequency-offset** tracking; the most robust mode.
  - FSK — non-coherent mark/space energy detection.
  - AFSK — Bell-202 (1200/2200 Hz); decodes on a clean path, marginal over-air.
  - PSK4 (QPSK), PSK8 (8-PSK), QAM16, QAM64 — decode clean files, fragile under
    noise. PSK/QAM acquire by correlating the received signal against the known
    preamble + sync symbols (timing, carrier phase, and AGC in one step).
  - OFDM64 / OFDM128 — multi-carrier with pilot equalization; higher throughput.
  - Experimental encoders: **chaos** (logistic-map spread spectrum), **freq-hop**
    (FSK on a known hopping carrier), **rotating** (16-QAM with a data-driven
    rotation the receiver tracks), **waterfall** (each byte a distinct frequency
    sweep, matched against 256 templates). Clean-channel only.
- **Signal quality** (`SignalQuality`): EVM for the constellation modes,
  energy-discrimination SNR for the frequency modes.

### Codecs Layer (crates/codecs)
- **Text codecs**: `raw`, `huffman` (ham-radio-optimized canonical Huffman with
  Q-code/abbreviation tokens), `ascii`, `utf8` — all with exact round-trip.
- **Voice codec**: `Codec2Voice` wraps the pure-Rust `codec2` crate (the FreeDV
  ham speech codec, 1200–3200 bps at 8 kHz). `tx --voice-in` / `rx --voice-out`
  carry digital voice as a VOICE-typed frame over any modem.
- **Audio utilities**: CW/Morse generation (configurable WPM/tone), voice-ID WAV
  playback, and noise generation for squelch triggering.

### Frame Layer (crates/frame)
- **Framing**: preamble `0x5A 0x5A 0x5A 0x5A` + CCSDS sync word
  `0x1A 0xCF 0xFC 0x1D`, followed by an 8-byte header (type, sequence, payload
  length, flags, checksum) and the payload.
- **Acquisition**: correlates the sync word at every bit offset, tolerating up to
  4 bit errors, with automatic **inversion (polarity) detection** for the BPSK
  180° ambiguity. A `sync_present()` check backs the `listen --monitor` activity
  indicator (transmission detected but undecodable).
- **Forward error correction**: two options, both auto-detected on receive.
  - **Reed-Solomon** over GF(256) (`reed-solomon` crate, 32 ECC bytes/block →
    corrects 16 byte errors/block), shortened so a short frame is not padded up
    to a full 255-byte block. `tx --fec`. Byte-burst protection.
  - **Soft-decision LDPC** (`labrador-ldpc` crate, CCSDS TC512, rate 1/2) — the
    weak-signal option, `tx --ldpc`. Decoded from per-bit soft values (LLRs) the
    BPSK demodulator produces, giving ~6 dB of coding gain against AWGN. Combined
    with the low-baud processing gain, BPSK decodes to about −24 dB channel SNR
    (below the noise floor). See `crates/frame/src/ldpc.rs`.
- **Interleaving** and **multimedia framing** modules exist for future use.

### Tools & CLI (crates/tools)
- **Unified CLI** (`openham`): `tx`, `rx`, `listen`, `generate`, `analyze`
  (placeholder), `info`.
- **Auto-detection**: `-m auto` tries the supported demodulators.
- **Preambles & options**: CW/voice ID, power/padding control, `--snr-db` test
  noise, `--fec`, `--monitor`.

## Current Implementation Status

### ✅ Working and tested
- BPSK and FSK — robust, including live mid-stream acquisition; recommended for
  on-air use.
- AFSK, PSK4, PSK8, QAM16, QAM64, OFDM64, OFDM128 — decode clean files; fragile
  or marginal under noise/over-air.
- Experimental encoders (chaos, freq-hop, rotating, waterfall) — decode on a
  clean channel; research-grade.
- Text codecs (raw/huffman/ascii/utf8) with exact round-trip.
- Reed-Solomon and soft-decision LDPC FEC, both transparent auto-detect.
- Channel-simulation + BER/FER metrics backbone; CLI round-trips, live
  acquisition, and sound-card smoke paths covered by `test_openham.sh`.

### ❌ Not implemented
- Hardware/SDR integration beyond sound-card audio.
- Opus codec (Codec2 digital voice is implemented; Opus is not).
- Plugin architecture (WASM), network protocols, GUI applications.
- Python bindings (PyO3 crate present but disabled in the workspace).

## Design Principles

### Safety and reliability
- **Memory safety**: no `unsafe` in the core paths; full Rust guarantees.
- **Error handling**: `Result` types throughout.
- **Measured, not claimed**: reliability is expressed as BER/FER-vs-SNR from the
  channel/metrics harness rather than a blanket "pass rate".

### Modularity
- **Trait-based**: clean `Modulator`/`Demodulator` and codec interfaces.
- **Focused crates**: core / modem / frame / codecs / tools with clear
  boundaries.
- **Extensible**: adding a modulation scheme is a new modem module plus
  registration in the CLI.

### Performance
- Efficient FFT/filtering; zero-copy where practical; `Send`/`Sync` for
  concurrency.

## Testing Strategy

- **Unit tests**: per-crate (`cargo test --workspace`).
- **Round-trip under noise**: deterministic seeds via `core::channel`.
- **Sweeps**: BER/FER vs SNR/Eb-N0, with a BPSK-vs-theory sanity check
  (`crates/modem/tests/ber_sweep.rs`,
  `crates/tools/tests/end_to_end.rs`).
- **End-to-end CLI**: `test_openham.sh` runs the suite plus modes × encodings,
  sample rates, UTF-8, `--fec`, live mid-stream acquisition, sound-card smoke,
  and error handling.
