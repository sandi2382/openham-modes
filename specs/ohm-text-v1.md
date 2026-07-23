# OpenHam Text Mode v1 Specification

## Overview

OpenHam Text Mode v1 (ohm.text.v1) is a simple, robust text communication mode for amateur radio. It provides reliable transmission of text messages using proven modulation schemes and efficient text encoding.

## Design Goals

- **Robust modulation**: BPSK and FSK are the robust, recommended carriers;
  AFSK, PSK4, PSK8, QAM16, QAM64, and OFDM64 are also supported
- **Efficient text encoding**: ham-radio-optimized Huffman compression
- **Optional FEC**: whole-frame Reed-Solomon (`--fec`) or soft-decision LDPC
  (`--ldpc`, weak-signal), auto-detected on receive
- **Amateur radio compliance**: no encryption, clear station identification
- **Simple implementation**: straightforward to implement and decode

## Technical Parameters

### Modulation Schemes

Robust and recommended: **BPSK** (best) and **FSK**. Also supported but less
robust: **AFSK**, **PSK4** (QPSK), **PSK8** (8-PSK), **QAM16**, **QAM64**, **OFDM64**. See
[../docs/signal-quality.md](../docs/signal-quality.md) for measured noise
behaviour and [../USAGE.md](../USAGE.md) for the full mode-status table.

#### BPSK (Binary Phase Shift Keying)
- **Symbol rate**: 125 baud (configurable)
- **Carrier frequency**: 1500 Hz (configurable)
- **Phase shift**: 0°/180°
- **Bandwidth**: ~250 Hz

#### FSK (Frequency Shift Keying)
- **Symbol rate**: 125 baud (configurable)
- **Mark frequency**: 1615 Hz (configurable)
- **Space frequency**: 1385 Hz (configurable)
- **Frequency shift**: 230 Hz

#### AFSK (Audio FSK)
- **Bell 202**: 1200 baud, 1200/2200 Hz
- **Bell 103**: 300 baud, 1070/1270 Hz  
- **VHF**: 1200 baud, 1200/2200 Hz
- **HF**: 300 baud, 1600/1800 Hz

#### OFDM (Orthogonal Frequency Division Multiplexing)
- **Subcarriers**: 64 with pilot equalization
- **Cyclic prefix**: For multipath resilience
- **Symbol rate**: 125 baud effective
- **Bandwidth**: ~2000 Hz

### Frame Structure

#### Preamble + Sync Word
```text
Preamble:  0x5A 0x5A 0x5A 0x5A     (bit + symbol timing)
Sync word: 0x1A 0xCF 0xFC 0x1D     (CCSDS, frame start)
```
- **Timing**: the `0x5A` preamble. Its two nibbles differ, so it alternates
  symbols in the multi-bit-per-symbol modes (PSK/QAM) as well as toggling bits —
  a *constant* preamble symbol would carry no timing information and give a
  broad, ambiguous correlation.
- **Frame start**: the CCSDS sync word `0x1A 0xCF 0xFC 0x1D`. The coherent PSK/QAM
  receivers correlate against the known preamble + sync symbols to recover symbol
  timing, carrier phase, and gain (AGC) in one step.

#### Frame Format
```text
| Preamble (4 B) | Sync word (4 B) | Header (8 B) | Payload (variable) |
```

The header is: frame type (1 B), sequence (2 B), payload length (2 B), flags
(1 B), checksum (2 B).

Acquisition:
- **Robust sync detection**: the sync word is correlated at every bit offset,
  tolerating up to 4 bit errors, so a transmission starting anywhere in a live
  stream is located.
- **Inversion tolerance**: automatic polarity correction (BPSK 180° ambiguity).
- **Optional FEC** (both transparently auto-detected on receive): `--fec`
  Reed-Solomon (32 ECC bytes/block, corrects 16 byte errors/block; shortened
  blocks so short frames are not padded to 255 bytes), or `--ldpc` soft-decision
  LDPC (CCSDS TC512, rate 1/2) — the weak-signal option that decodes below the
  noise floor (~−24 dB channel SNR on BPSK).
- **Variable payload**: text-dependent length.

## Text Encoding

### Huffman Compression

Canonical Huffman encoding optimized for amateur radio text with:

#### Ham Radio Token Support
**Q-codes** (mapped to Unicode Private Use Area):
- QRZ, QRM, QRO, QRP, QRS, QRT, QRB, QSB
- QSL, QSO, QSY, QTH, and others

**Common abbreviations**:
- CQ, DE, BK, KN, K, AR, SK, YL, OM, 73
- Standard amateur radio shorthand

#### Character Encoding
- **Primary**: UTF-8 Unicode support
- **Compression**: Ham radio optimized Huffman table
- **Fallback**: ASCII for compatibility
- **Reconstruction**: Exact round-trip guarantee

### ASCII Codec

Uncompressed text transmission:
- **Direct encoding**: One-to-one character mapping
- **Full UTF-8 support**: Complete Unicode compatibility
- **No compression**: Maximum compatibility
- **Exact preservation**: Perfect reconstruction

## Protocol Operation

### Transmission Sequence

1. **Optional preamble** (user configurable):
   - CW identification
   - Voice announcement
   - Pink noise trigger

2. **Digital transmission**:
   - Sync pattern transmission
   - Text encoding (Huffman or ASCII)
   - Modulation and transmission

3. **Frame detection**:
   - Sync pattern correlation
   - Bit alignment search (8 positions)
   - Polarity correction if needed

### Error Handling

- **Sync detection**: Robust correlation with tolerance
- **Bit alignment**: Multiple position scanning
- **Polarity correction**: Automatic inversion detection
- **Frame validation**: Basic integrity checking

## Implementation Guidelines

### Audio Parameters

- **Sample Rate**: 48 kHz (configurable)
- **Bit Depth**: 16-bit PCM
- **Channels**: Mono
- **Format**: WAV (uncompressed)

### Performance Requirements

- **Frequency accuracy**: ±10 Hz recommended
- **Timing accuracy**: ±1% symbol timing
- **Signal-to-noise ratio**: Variable by modulation scheme
- **Processing**: Real-time capable on modern hardware

### Software Implementation

```rust
// Example implementation structure
pub struct OhmTextV1 {
    modulator: Box<dyn Modulator>,      // BPSK/FSK/AFSK/OFDM
    demodulator: Box<dyn Demodulator>,
    text_codec: Box<dyn TextCodec>,     // Huffman or ASCII
    sync_detector: SyncDetector,
}
```

## Testing and Validation

### Test Coverage

The test suite (`cargo test --workspace` plus `test_openham.sh`) covers:
- Clean round-trip for the decoding modes (BPSK, FSK, AFSK, PSK4, PSK8, QAM16, QAM64, OFDM64)
  across all text codecs (raw/huffman/ascii/utf8).
- Round-trip **under noise** with deterministic seeds, and BER/FER-vs-SNR
  sweeps with a BPSK-vs-theory reference.
- Live mid-stream acquisition (a transmission starting at an arbitrary offset).
- `--fec` round-trip with transparent auto-detection.
- Sound-card smoke paths and CLI error handling.

Reliability is reported as measured BER/FER vs SNR rather than a blanket pass
rate; see [../docs/signal-quality.md](../docs/signal-quality.md).

### Test Cases

Available in the suite:
- **Grid testing**: modulation × codec × options matrix
- **Round-trip validation**: exact content matching
- **Auto-detection**: multi-demodulator testing
- **Edge cases**: error handling and recovery

## On-Air Protocol

### Station Identification

Recommended preamble sequence:
1. **CW identification**: Transmitting station callsign
2. **Voice announcement**: "Experimental digital transmission using OpenHam Text Mode"
3. **Digital transmission**: Text payload with frame sync

### Compliance

- **No encryption**: All data transmitted in clear
- **Proper identification**: Station callsign in preamble
- **Band plan compliance**: Use appropriate digital frequencies
- **Power limits**: Respect license class restrictions

## Current Status

### ✅ Working — all modes decode (RX + TX)
- **BPSK, FSK**: robust, recommended (including live mid-stream acquisition).
- **AFSK, PSK4, PSK8, QAM16, QAM64, OFDM64, OFDM128**: decode clean files;
  fragile/marginal under noise (QAM is high-throughput and needs good SNR).
- **Experimental encoders** (chaos, freq-hop, rotating, waterfall): decode on a
  clean channel; research-grade.
- **Text codecs**: raw/huffman/ascii/utf8, exact round-trip.
- **FEC**: whole-frame Reed-Solomon (`--fec`) and soft-decision LDPC (`--ldpc`),
  transparent auto-detect.
- **CLI tool**: tx/rx/listen/generate/info.

## Usage Examples

### Basic Transmission
```bash
# BPSK with Huffman compression
./openham tx -o signal.wav -t "Hello from S56SPZ" -c S56SPZ -m bpsk

# OFDM64 with ASCII encoding
./openham tx -o signal.wav -t "Test message" -c S56SPZ -m ofdm64 --encoding ascii

# Add Reed-Solomon FEC (auto-detected on receive)
./openham tx -o signal.wav -t "Test message" -c S56SPZ -m bpsk --fec
```

### Reception
```bash
# Auto-detection
./openham rx -i signal.wav -m auto

# Specific modulation
./openham rx -i signal.wav -m bpsk -o decoded.txt
```

## References

- [OpenHam Modes Repository](https://github.com/sandi2382/openham-modes)
- [USAGE.md](../USAGE.md) - Detailed usage instructions
- [ARCHITECTURE.md](../docs/ARCHITECTURE.md) - Technical architecture
- Amateur Radio Digital Communication Standards

---

**Status**: Experimental — BPSK/FSK usable on-air; other modes vary (see table)  
**Version**: 1.0 (draft)  
**Test Status**: measured BER/FER vs SNR; see docs/signal-quality.md  
**Contact**: See repository for current maintainers