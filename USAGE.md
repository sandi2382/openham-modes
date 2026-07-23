# OpenHam Digital Modes — Usage Guide

## Overview

OpenHam is an experimental digital-modes library for amateur radio. It provides
several modulation schemes (BPSK, FSK, AFSK, PSK, QAM, OFDM and a few research
modes), text codecs, optional forward error correction (Reed-Solomon and
soft-decision LDPC), CW/voice identification preambles, WAV file I/O, and live
sound-card transmit/receive.

Everything is driven by a single `openham` binary with subcommands.

## Disclaimer

**THIS SOFTWARE IS PROVIDED "AS IS" WITHOUT WARRANTY OF ANY KIND.** The authors
and contributors are not responsible for any issues, problems, interference, or
damage that may result from the use of this software.

- Users are solely responsible for ensuring compliance with local amateur radio
  regulations, licensing requirements, and band plans.
- This is experimental software intended for research and educational purposes.
  Use at your own risk.
- No guarantee is provided regarding signal quality, compatibility, or fitness
  for any particular purpose.
- Always test thoroughly before using on-air and ensure proper amateur radio
  identification procedures.

## Mode status (what actually works)

Reliability is honest, not aspirational. "File round-trip" means a clean WAV
decodes back to the original text; "over-air" means it survives a real
speaker→microphone or radio path.

| Mode (`-m`)        | File round-trip | Over-air | Notes |
|--------------------|:---------------:|:--------:|-------|
| `bpsk`             | ✅ | ✅ **best** | Coherent BPSK with carrier phase + frequency recovery. The most robust mode; acquires mid-stream. |
| `fsk`              | ✅ | ✅ good | Non-coherent mark/space energy detection. Robust. |
| `afsk`             | ✅ | ⚠️ marginal | Bell-202 1200/2200 Hz. Decodes on a clean path; over-air the speaker/mic frequency response biases tone energy. |
| `psk4` (QPSK)      | ✅ | ⚠️ fragile | Decodes clean files; sensitive to noise. |
| `psk8` (8-PSK)     | ✅ | ⚠️ fragile | Decodes clean files via the framed pipeline; sensitive to noise. Needs the preamble to lock its 8-fold phase. |
| `qam16` (16-QAM)   | ✅ | ⚠️ fragile | Decodes clean files; higher throughput, needs good SNR. Correlation acquisition against the preamble+sync. |
| `qam64` (64-QAM)   | ✅ | ⚠️ fragile | Decodes clean files; highest throughput, needs the best SNR (dense constellation). |
| `ofdm64`           | ✅ | ⚠️ fragile | 64-subcarrier OFDM; decodes clean files, loses frames under noise. |
| `ofdm128`          | ✅ | ⚠️ fragile | 128-subcarrier OFDM; higher throughput, decodes clean files. |
| `chaos`            | ✅ | ⚠️ experimental | Chaotic spread spectrum (logistic-map spreading); decodes clean files. |
| `freq-hop`         | ✅ | ⚠️ experimental | FSK on a known frequency-hopping carrier; decodes clean files. |
| `rotating`         | ✅ | ⚠️ experimental | 16-QAM with a data-driven constellation rotation; decodes clean files. |
| `waterfall`        | ✅ | ⚠️ experimental | Each byte is a distinct frequency sweep; slow "visual" mode, decodes clean files. |

All modes now decode (RX + TX). For practical contacts, use **bpsk** (first
choice) or **fsk** — they are the only ones robust over-air. Everything else
works on a clean channel but is fragile under noise; use those when you have a
strong signal or are experimenting.

## Quick start

### Build

```bash
cargo build --release
```

The binary is `./target/release/openham`.

### Subcommands

- `tx`       — transmit data (to a WAV file and/or the sound card)
- `rx`       — decode a WAV file
- `listen`   — continuous live decode from the sound card
- `generate` — generate test signals
- `analyze`  — (placeholder) signal analysis
- `info`     — show capabilities (`--modulations`, `--encodings`, `--frames`, `--all`)

Run `openham <subcommand> --help` for the full option list.

## Transmit (`tx`)

### Basic text transmission

```bash
# BPSK (recommended) to a WAV file
./target/release/openham tx -o output.wav -t "Hello World" -c S56SPZ -m bpsk

# FSK
./target/release/openham tx -o output.wav -t "Hello World" -c S56SPZ -m fsk

# AFSK (Bell-202)
./target/release/openham tx -o output.wav -t "Hello World" -c S56SPZ -m afsk

# OFDM (64 subcarriers)
./target/release/openham tx -o output.wav -t "Hello World" -c S56SPZ -m ofdm64
```

### Transmit from a file

```bash
./target/release/openham tx -o output.wav -f message.txt -c S56SPZ -m bpsk
```

### Text encoding

The encoding flag is `--encoding` and must match on the receiving side
(except `auto` mode). Values: `raw`, `huffman` (default), `ascii`, `utf8`.

```bash
# Huffman (default): ham-radio-optimized canonical Huffman
./target/release/openham tx -o output.wav -t "CQ DE S56SPZ" -c S56SPZ -m bpsk --encoding huffman

# UTF-8 passthrough (full Unicode, no compression)
./target/release/openham tx -o output.wav -t "Pozdrav 73" -c S56SPZ -m bpsk --encoding utf8
```

### Forward error correction (`--fec`, `--ldpc`)

Two FEC options protect the whole frame; both are **auto-detected** on receive,
so no matching flag is needed on `rx`:

- **`--fec`** — Reed-Solomon. Survives a burst of byte errors that would
  otherwise break the frame. Modest size increase.
- **`--ldpc`** — soft-decision LDPC (the **weak-signal** option). Much larger
  coding gain against noise: it decodes far below the noise floor, especially at
  a low `--symbol-rate`. Larger signal (rate 1/2). bpsk only.

```bash
# Reed-Solomon
./target/release/openham tx -o output.wav -t "Hello World" -c S56SPZ -m bpsk --fec
./target/release/openham rx -i output.wav -m bpsk     # decodes with or without FEC

# LDPC weak-signal
./target/release/openham tx -o weak.wav -t "CQ DE S56SPZ K" -c S56SPZ -m bpsk --ldpc
./target/release/openham rx -i weak.wav -m bpsk
```

**Decoding below the noise floor.** BPSK at a low baud already gets large
matched-filter processing gain (~26 dB at 125 baud / 48 kHz), so plain BPSK
decodes well below 0 dB channel SNR; adding `--ldpc` extends the reach several dB
further. Measured example (plain vs `--ldpc`, single-tone AWGN):

```bash
# Plain BPSK fails from about -19 dB down; --ldpc still decodes to about -24 dB.
./target/release/openham tx -o s.wav -t "CQ DE S56SPZ K" -c S56SPZ -m bpsk --padding 0 --ldpc --snr-db -22
./target/release/openham rx -i s.wav -m bpsk
```

(`--snr-db` accepts negative values. Use `--padding 0` when measuring SNR so the
silence padding does not dilute the noise calibration.)

### Generating noisy test signals (`--snr-db`)

Add calibrated AWGN to the output for testing robustness:

```bash
./target/release/openham tx -o noisy.wav -t "CQ DE S56SPZ K" -c S56SPZ -m bpsk --snr-db 6
./target/release/openham rx -i noisy.wav -m bpsk
```

### Identification preambles

```bash
# CW identification before the data
./target/release/openham tx -o output.wav -t "Hello" -c S56SPZ -m bpsk --cw-preamble

# Custom CW text / speed / tone
./target/release/openham tx -o output.wav -t "Hello" -c S56SPZ -m bpsk \
    --cw-preamble --cw-text "DE S56SPZ" --cw-wpm 18 --cw-freq 700

# Pre-recorded voice ID (WAV) before the data
./target/release/openham tx -o output.wav -t "Hello" -c S56SPZ -m bpsk \
    --voice-announce --voice-file voice_id.wav
```

### Sound-card transmit (live)

```bash
# Play the transmission out of the default output device (into a connected radio)
./target/release/openham tx -t "CQ DE S56SPZ K" -c S56SPZ -m bpsk --play

# Choose an output device
./target/release/openham tx -t "CQ DE S56SPZ K" -c S56SPZ -m bpsk --play --device "USB Audio"

# Interactive keyboard QSO: type a line, press Enter to send each
./target/release/openham tx -c S56SPZ -m bpsk --play --interactive
```

`-o`/`--output` is optional when `--play` is given (and vice-versa); supply at
least one.

### Digital voice (Codec2)

Transmit speech using the Codec2 low-bitrate voice codec (the one FreeDV uses).
The input speech WAV is resampled to 8 kHz mono, Codec2-compressed (~3200 bps),
framed, and modulated like any other payload. On receive, `--voice-out` writes
the decoded speech to a WAV.

```bash
# Transmit a speech clip as digital voice over BPSK
./target/release/openham tx -o voice.wav --voice-in speech.wav -c S56SPZ -m bpsk

# Decode it back to audio
./target/release/openham rx -i voice.wav -m bpsk --voice-out decoded.wav
```

`--voice-in` overrides `--text`/`--file`. Any modulation works, but bpsk/fsk are
the robust choices. A clip must fit one frame (a few seconds at 3200 bps);
Codec2 is lossy, so the decoded audio is intelligible speech, not a bit-exact
copy.

## Receive from a file (`rx`)

```bash
# Decode, printing to the console
./target/release/openham rx -i signal.wav -m bpsk

# Decode and write the text to a file
./target/release/openham rx -i signal.wav -m bpsk -o decoded.txt

# Auto-detect the modulation (tries the supported demodulators)
./target/release/openham rx -i signal.wav -m auto
```

Notes:
- `--encoding` must match the transmitter (default `huffman`).
- When `-o` is used and exactly one message is decoded, the output file contains
  the raw decoded text with no prefixes, for exact round-trip comparison.
- Each decoded message prints a quality line (SNR / EVM) — see
  [docs/signal-quality.md](docs/signal-quality.md).

## Continuous live decode (`listen`)

`listen` decodes continuously from the sound card (or an input device).

```bash
# List available audio input devices
./target/release/openham listen --list-devices

# Listen on the default input, BPSK
./target/release/openham listen -m bpsk

# Try the supported demodulators at once
./target/release/openham listen -m auto

# Activity monitor: also flag transmissions that are present but too weak to
# decode (sync word found, no valid frame). Off by default.
./target/release/openham listen -m bpsk --monitor
```

Useful options: `--squelch <rms>` (skip near-silent input), `--input <device>`,
`--sample-rate`, `--center-freq`, `--symbol-rate`, `--encoding`.

See [docs/signal-quality.md](docs/signal-quality.md) for what `--monitor` prints.

## Signal generation (`generate`)

```bash
# Sine wave at 1000 Hz for 3 seconds
./target/release/openham generate -o test_sine.wav -s sine --frequency 1000 -d 3

# White noise for 2 seconds
./target/release/openham generate -o test_noise.wav -s noise -d 2

# Frequency sweep / chirp
./target/release/openham generate -o test_sweep.wav -s sweep --frequency 500 -d 5

# Two-tone and Morse test patterns
./target/release/openham generate -o test_twotone.wav -s two-tone -d 2
./target/release/openham generate -o test_morse.wav  -s morse --frequency 600 -d 3
```

Signal types: `sine`, `noise`, `test-pattern`, `sweep`, `morse`, `two-tone`,
`chirp`.

## Frame format

A transmission is framed as:

```
| Preamble (0x5A 0x5A 0x5A 0x5A) | Sync word (0x1A 0xCF 0xFC 0x1D) | Frame |
```

- The **preamble** provides bit timing; the **sync word** (CCSDS) marks the
  frame start.
- The receiver correlates the sync word at every bit offset, tolerating up to 4
  bit errors, and is **inversion-tolerant** (it handles the 180° BPSK phase
  ambiguity automatically).
- The **frame** is an 8-byte header (type, sequence, payload length, flags,
  checksum) followed by the payload. With `--fec`, the whole frame is
  Reed-Solomon encoded and transparently decoded on receive.

## Testing

```bash
# Full suite: Rust tests + end-to-end CLI checks
./test_openham.sh
```

The script builds release, runs `cargo test --workspace`, then exercises the CLI
across modes × encodings, sample rates, UTF-8, `--fec`, live mid-stream
acquisition, the sound-card smoke paths, and error handling.

Targeted runs:

```bash
cargo test --workspace
cargo test -p openham-modem --test ber_sweep -- --nocapture     # BPSK BER vs theory
```

## Command-line reference

Use `--help` on any subcommand for the authoritative, current list:

```bash
./target/release/openham --help
./target/release/openham tx --help
./target/release/openham rx --help
./target/release/openham listen --help
```

### Global flags (per subcommand)

- `-v, --verbose` — verbose output
- `--debug` — debug logging (or set `RUST_LOG=debug`)

## Technical parameters

### Audio

- Sample rate: 48 kHz default (`--sample-rate`)
- 16-bit PCM, mono WAV

### Defaults

| Mode | Symbol rate | Carrier / tones |
|------|-------------|-----------------|
| BPSK | 125 baud | 1500 Hz carrier, 0°/180° |
| FSK  | 125 baud | 1385/1615 Hz (230 Hz shift) |
| AFSK | 1200 baud | Bell-202: 1200/2200 Hz |
| OFDM64 | — | 64 subcarriers with pilot equalization |

(Symbol rate and center frequency are configurable with `--symbol-rate` and
`--center-freq`.)

## Troubleshooting

- **Build errors** — ensure the Rust toolchain is current (`rustup update`).
- **Nothing decodes** — confirm `-m` and `--encoding` match the transmitter, or
  use `-m auto`. Check the SNR/EVM line; weak signals may need `--fec`.
- **A mode "doesn't work"** — check the mode-status table above; only
  bpsk/fsk/afsk/psk4/psk8/qam16/qam64/ofdm64 decode, and only bpsk/fsk are robust over-air.
- **No audio on `listen`/`--play`** — run `listen --list-devices`, pick the right
  device with `--input`/`--device`, and check OS audio routing.

### Debug / verbose

```bash
RUST_LOG=debug ./target/release/openham tx -o output.wav -t "Debug" -c S56SPZ -m bpsk
./target/release/openham -v rx -i signal.wav -m bpsk    # if -v precedes the subcommand
```

## See also

- [README.md](README.md) — project overview and policy
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — technical architecture
- [docs/signal-quality.md](docs/signal-quality.md) — SNR/EVM and noise behaviour
- [specs/ohm-text-v1.md](specs/ohm-text-v1.md) — text-mode specification
