# Reception quality and noise robustness

When you receive a transmission, `openham rx` prints a quality line per decoded
message, for example:

```
Message 1 (bpsk): SNR: 37.4 dB, EVM: 1.4%
  CQ DE S56SPZ TEST 123 K
```

This page explains those numbers, how each mode behaves under noise, and how
much noise is "too much" per mode.

## What the numbers mean

- **SNR (dB)** — an estimate of the *post-detection* signal-to-noise ratio,
  measured from the recovered symbols. It includes the matched-filter
  processing gain (≈ `10·log10(samples_per_symbol)`, ~26 dB at 48 kHz / 125
  baud), so it reads higher than the raw on-air channel SNR. Treat it as a
  relative "how clean is the decode" indicator: higher is better.
- **EVM (%)** — error vector magnitude: how far the received constellation
  points sit from their ideal positions, as a percentage. Lower is better.
  Only meaningful for the phase/amplitude modes (BPSK, …) that have a
  constellation; the frequency modes report EVM as 0.

### Per-mode behaviour

| Mode | SNR estimate | EVM | Notes |
|------|--------------|-----|-------|
| **bpsk** | tracks noise well | tracks noise well | Coherent; EVM is the most direct quality indicator. |
| **fsk**  | tracks noise well | n/a (0) | Non-coherent; SNR is the mark/space energy-discrimination ratio. |
| **afsk** | limited | n/a (0) | Bell-202 tones are not orthogonal, so the discrimination ratio floors around ~16 dB and only drops once noise is severe. Use it as a coarse indicator. |
| **psk4 / ofdm64** | not yet populated | not yet populated | Quality metrics not implemented for these demods. |

## How much noise is too much (per mode)

Measured frame-error-rate vs. on-air channel SNR (real AWGN, ~30-byte payload).
"Reliable" means ~0 frame errors; numbers are approximate and depend on payload
length.

| Mode | Reliable down to (channel SNR) | Robustness |
|------|-------------------------------|------------|
| **bpsk**  | ~5 dB | Excellent — near theoretical BPSK; the most robust mode. |
| **fsk**   | ~5 dB | Excellent. |
| **afsk**  | ~25 dB | Works only on a clean band; degrades fast below ~20 dB. |
| **psk4**  | not robust | Decodes clean but fails under even mild noise. |
| **psk8**  | not robust | Decodes clean files (framed pipeline); denser constellation, fails under mild noise. |
| **qam16** | not robust | Decodes clean files; higher throughput, needs good SNR. |
| **qam64** | not robust | Decodes clean files; highest throughput, needs the best SNR (dense constellation). |
| **ofdm64**| not robust | Decodes clean but loses ~⅓ of frames at 25 dB. |

These are **raw-channel figures without FEC**. Two FEC options (both
auto-detected on receive) lower the SNR needed for a reliable decode:

- **`--fec`** (Reed-Solomon) lets a frame survive a burst of byte errors that
  would otherwise break it.
- **`--ldpc`** (soft-decision LDPC) is the **weak-signal** option — it adds ~6 dB
  of coding gain against noise. On BPSK, where the low-baud matched filter
  already provides ~26 dB of processing gain, `--ldpc` extends a clean decode to
  about **−24 dB channel SNR** (below the noise floor), several dB past where
  plain BPSK fails. Lower the `--symbol-rate` for even more reach.

Measure it: `openham tx -o s.wav -t "CQ DE S56SPZ K" -c S56SPZ -m bpsk --padding 0
--ldpc --snr-db -22` then `openham rx -i s.wav -m bpsk` decodes, while the same
without `--ldpc` does not.

**Recommendation for on-air use:** prefer **bpsk** or **fsk**. They are the only
modes that are both robust to noise and able to acquire a transmission at an
arbitrary point in a live audio stream.

## Detecting weak / undecodable activity (`listen --monitor`)

In continuous `listen` mode, pass `--monitor` to get an activity indicator when
a transmission is present but too weak or corrupt to fully decode. The receiver
correlates the sync word at every bit offset (tolerating up to 4 bit errors); if
it finds the sync word but no valid frame follows, it prints, once per burst:

```
[14:32:01 signal | SNR  12.3 dB | ◌ receiving — too weak to decode
```

This tells you *someone is transmitting and you're almost copying them* — useful
for nudging antenna/gain or asking for a repeat. It is off by default so a quiet
band stays quiet; the indicator resets after the band goes silent.

## Measuring it yourself

- Add calibrated noise to a transmission and watch it decode:
  ```
  openham tx -o sig.wav -t "CQ DE S56SPZ K" -c S56SPZ -m bpsk --snr-db 6
  openham rx -i sig.wav -m bpsk
  ```
- Generate the full BER/FER-vs-SNR curves from the test harness:
  ```
  cargo test -p openham-modem --test ber_sweep -- --nocapture          # BPSK vs theory
  cargo test -p openham-tools --test end_to_end working_modes_fer_vs_snr -- --ignored --nocapture
  ```
