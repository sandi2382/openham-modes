//! OpenHam - Unified transmission and reception tool for all digital modes
//! 
//! This is the main entry point that provides a unified interface for:
//! - Standard modulation schemes (AFSK, BPSK, FSK, PSK, QAM, OFDM)
//! - Experimental encoders (chaos, frequency hopping, constellation rotation, waterfall)
//! - Multimedia framing with compression and fragmentation
//! - CW preambles and voice announcements with pink noise triggers
//! - Both transmission and reception capabilities with auto-detection

use clap::{Parser, Subcommand, ValueEnum};
use anyhow::{Result, Context};
use std::path::PathBuf;
use std::time::Instant;
use tracing::{info, debug, warn};
use serde::{Serialize, Deserialize};

use openham_core::buffer::Complex;
use openham_modem::prelude::*;
use openham_frame::prelude::*;
use openham_codecs::prelude::*;

/// Waterfall per-byte sweep duration (seconds). Each byte is a 32-step frequency
/// sweep; the receiver correlates against all 256 templates, so keep it short
/// enough to decode in reasonable time while staying a slow "visual" mode.
const WATERFALL_SWEEP_SECS: f64 = 0.1;

/// OpenHam unified digital modes tool
#[derive(Parser)]
#[command(name = "openham")]
#[command(about = "OpenHam unified digital modes transmission and reception tool")]
#[command(version = "0.1.0")]
#[command(long_about = "
OpenHam is a comprehensive amateur radio digital modes tool supporting:
- Multiple modulation schemes (BPSK, FSK, AFSK, PSK, QAM, OFDM)
- Experimental encoders for research and development
- Multimedia frame transmission with compression
- CW preambles and voice announcements
- Real-time listening and auto-detection modes
")]
pub struct Cli {
    /// Enable verbose output
    #[arg(short, long, global = true)]
    verbose: bool,
    
    /// Enable debug output
    #[arg(long, global = true)]
    debug: bool,
    
    /// Configuration file
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Transmit data using various modulation schemes
    Tx(TransmitConfig),
    /// Receive and decode transmissions
    Rx(ReceiveConfig),
    /// Continuous listening mode with auto-detection
    Listen(ListenConfig),
    /// Analyze signal files
    Analyze(AnalyzeConfig),
    /// Generate test signals and patterns
    Generate(GenerateConfig),
    /// Show configuration and capabilities
    Info(InfoConfig),
}

/// Transmission configuration
#[derive(Parser, Clone, Serialize, Deserialize)]
pub struct TransmitConfig {
    /// Output audio file (optional if --play is given)
    #[arg(short, long)]
    pub output: Option<PathBuf>,

    /// Play the transmission to the sound card (for a connected radio)
    #[arg(long)]
    pub play: bool,

    /// Output audio device name for --play (default: system default)
    #[arg(long)]
    pub device: Option<String>,

    /// Interactive transmit: read messages from stdin and play each (keyboard QSO)
    #[arg(long)]
    pub interactive: bool,

    /// Input text to transmit
    #[arg(short, long)]
    pub text: Option<String>,
    
    /// Input file to transmit
    #[arg(short, long)]
    pub file: Option<PathBuf>,

    /// Digital voice: input speech WAV to Codec2-encode and transmit (any sample
    /// rate; resampled to 8 kHz mono). Overrides --text/--file. Decode with
    /// `rx --voice-out`.
    #[arg(long)]
    pub voice_in: Option<PathBuf>,

    /// Station callsign
    #[arg(short, long, default_value = "NOCALL")]
    pub callsign: String,
    
    /// Modulation scheme
    #[arg(short, long, default_value = "bpsk")]
    pub modulation: ModulationType,
    
    /// Text encoding scheme
    #[arg(long, default_value = "huffman")]
    pub encoding: EncodingType,
    
    /// Frame type
    #[arg(long, default_value = "standard")]
    pub frame_type: FrameType,

    /// Add AWGN to the output at this target SNR in dB (for generating noisy
    /// test signals). Omit for a clean signal. Accepts negative values, e.g.
    /// `--snr-db -12` for a signal below the noise floor.
    #[arg(long, allow_hyphen_values = true)]
    pub snr_db: Option<f64>,

    /// Protect the payload with Reed-Solomon FEC (more robust, larger signal).
    /// The receiver detects and decodes it automatically.
    #[arg(long)]
    pub fec: bool,

    /// Protect the frame with soft-decision LDPC FEC — the weak-signal option.
    /// Much larger coding gain than --fec against noise (decodes far below the
    /// noise floor, especially at a low --symbol-rate), auto-detected on receive
    /// (bpsk only). Overrides --fec when both are given.
    #[arg(long)]
    pub ldpc: bool,

    /// Sample rate in Hz
    #[arg(long, default_value = "48000")]
    pub sample_rate: f64,
    
    /// Center frequency in Hz
    #[arg(long, default_value = "1500")]
    pub center_freq: f64,
    
    /// Symbol rate in Hz
    #[arg(long, default_value = "125")]
    pub symbol_rate: f64,
    
    /// Enable CW preamble
    #[arg(long)]
    pub cw_preamble: bool,
    
    /// CW preamble text (default: "DE {callsign}")
    #[arg(long)]
    pub cw_text: Option<String>,
    
    /// CW speed in WPM
    #[arg(long, default_value = "20")]
    pub cw_wpm: u32,
    
    /// CW tone frequency in Hz
    #[arg(long, default_value = "600")]
    pub cw_freq: f64,
    
    /// Enable voice announcement
    #[arg(long)]
    pub voice_announce: bool,
    
    /// Voice announcement audio file
    #[arg(long)]
    pub voice_file: Option<PathBuf>,
    
    /// Enable pink noise trigger (for squelch)
    #[arg(long)]
    pub pink_noise: bool,
    
    /// Pink noise duration in seconds
    #[arg(long, default_value = "0.5")]
    pub pink_noise_duration: f64,
    
    /// Enable compression for multimedia frames
    #[arg(long)]
    pub compress: bool,
    
    /// Fragment large messages
    #[arg(long)]
    pub fragment: bool,
    
    /// Maximum fragment size in bytes
    #[arg(long, default_value = "1024")]
    pub fragment_size: usize,
    
    /// Transmission power level (0.0-1.0)
    #[arg(long, default_value = "0.8")]
    pub power: f64,
    
    /// Add silence padding in seconds
    #[arg(long, default_value = "1.0")]
    pub padding: f64,
}

/// Reception configuration
#[derive(Parser, Clone, Serialize, Deserialize)]
pub struct ReceiveConfig {
    /// Input audio file
    #[arg(short, long)]
    pub input: PathBuf,
    
    /// Output text file (optional)
    #[arg(short, long)]
    pub output: Option<PathBuf>,

    /// Digital voice: write decoded Codec2 speech to this WAV (8 kHz mono). Only
    /// voice frames are written here.
    #[arg(long)]
    pub voice_out: Option<PathBuf>,

    /// Modulation scheme to decode (or "auto" for detection)
    #[arg(short, long, default_value = "auto")]
    pub modulation: String,

    /// Text encoding to decode with (must match the transmitter)
    #[arg(long, default_value = "huffman")]
    pub encoding: EncodingType,

    /// Sample rate in Hz
    #[arg(long, default_value = "48000")]
    pub sample_rate: f64,
    
    /// Center frequency in Hz (or "auto" for scanning)
    #[arg(long, default_value = "1500")]
    pub center_freq: f64,
    
    /// Symbol rate in Hz (or "auto" for detection)
    #[arg(long, default_value = "125")]
    pub symbol_rate: f64,
    
    /// Auto-detect frame format
    #[arg(long)]
    pub auto_detect: bool,
    
    /// Sensitivity threshold (0.0-1.0)
    #[arg(long, default_value = "0.3")]
    pub threshold: f64,
    
    /// Enable all decoders
    #[arg(long)]
    pub all_modes: bool,
}

/// Listening mode configuration
#[derive(Parser, Clone)]
pub struct ListenConfig {
    /// Audio input device or file
    #[arg(short, long, default_value = "default")]
    pub input: String,
    
    /// Output directory for decoded messages
    #[arg(short, long)]
    pub output_dir: Option<PathBuf>,
    
    /// Sample rate in Hz
    #[arg(long, default_value = "48000")]
    pub sample_rate: f64,
    
    /// Center frequency in Hz
    #[arg(long, default_value = "1500")]
    pub center_freq: f64,

    /// Modulation to decode (or "auto" to try all)
    #[arg(short, long, default_value = "auto")]
    pub modulation: String,

    /// Symbol rate in Hz
    #[arg(long, default_value = "125")]
    pub symbol_rate: f64,

    /// Text encoding to decode with
    #[arg(long, default_value = "huffman")]
    pub encoding: EncodingType,

    /// Auto-detect all supported modes
    #[arg(long)]
    pub auto_detect: bool,

    /// Squelch threshold: skip processing when input RMS is below this (0.0-1.0)
    #[arg(long, default_value = "0.005")]
    pub squelch: f64,

    /// List available audio devices and exit
    #[arg(long)]
    pub list_devices: bool,

    /// Scan frequency range
    #[arg(long)]
    pub frequency_scan: bool,

    /// Frequency scan range in Hz
    #[arg(long, default_value = "3000")]
    pub scan_range: f64,

    /// Show an activity indicator when a transmission is detected but too weak
    /// to decode (sync word found, no valid frame). Off by default.
    #[arg(long)]
    pub monitor: bool,
}

/// Analysis configuration
#[derive(Parser, Clone)]
pub struct AnalyzeConfig {
    /// Input audio file
    #[arg(short, long)]
    pub input: PathBuf,
    
    /// Output analysis file
    #[arg(short, long)]
    pub output: Option<PathBuf>,
    
    /// Analysis type
    #[arg(short, long, default_value = "spectrum")]
    pub analysis: AnalysisType,
    
    /// Sample rate in Hz
    #[arg(long, default_value = "48000")]
    pub sample_rate: f64,
    
    /// FFT size for spectrum analysis
    #[arg(long, default_value = "1024")]
    pub fft_size: usize,
    
    /// Generate plots
    #[arg(long)]
    pub plot: bool,
}

/// Signal generation configuration
#[derive(Parser, Clone)]
pub struct GenerateConfig {
    /// Output audio file
    #[arg(short, long)]
    pub output: PathBuf,
    
    /// Signal type to generate
    #[arg(short, long, default_value = "test-pattern")]
    pub signal: SignalType,
    
    /// Duration in seconds
    #[arg(short, long, default_value = "10.0")]
    pub duration: f64,
    
    /// Sample rate in Hz
    #[arg(long, default_value = "48000")]
    pub sample_rate: f64,
    
    /// Frequency in Hz
    #[arg(long, default_value = "1000")]
    pub frequency: f64,
    
    /// Amplitude (0.0-1.0)
    #[arg(long, default_value = "0.5")]
    pub amplitude: f64,
}

/// Info configuration
#[derive(Parser, Clone)]
pub struct InfoConfig {
    /// Show modulation schemes
    #[arg(long)]
    pub modulations: bool,
    
    /// Show frame types
    #[arg(long)]
    pub frames: bool,
    
    /// Show encodings
    #[arg(long)]
    pub encodings: bool,
    
    /// Show all capabilities
    #[arg(long)]
    pub all: bool,
}

/// Supported modulation types
#[derive(ValueEnum, Clone, Debug, Serialize, Deserialize)]
pub enum ModulationType {
    Afsk,
    Bpsk,
    Fsk,
    Psk4,
    Psk8,
    Qam16,
    Qam64,
    Ofdm64,
    Ofdm128,
    // Experimental
    Chaos,
    FreqHop,
    Rotating,
    Waterfall,
}

/// Supported encoding types
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EncodingType {
    Raw,
    Huffman,
    Ascii,
    Utf8,
}

/// Supported frame types
#[derive(ValueEnum, Clone, Debug, Serialize, Deserialize)]
pub enum FrameType {
    Standard,
    Multimedia,
    Beacon,
    Emergency,
}

/// Analysis types
#[derive(ValueEnum, Clone, Debug)]
pub enum AnalysisType {
    Spectrum,
    Waterfall,
    Constellation,
    EyeDiagram,
    All,
}

/// Signal generation types
#[derive(ValueEnum, Clone, Debug)]
pub enum SignalType {
    Sine,
    Noise,
    TestPattern,
    Sweep,
    Morse,
    TwoTone,
    Chirp,
}

/// Main transmission coordinator with full feature support
pub struct TransmissionCoordinator {
    config: TransmitConfig,
    modulator: Box<dyn Modulator>,
    announcement_samples: Vec<Complex>,
}

impl TransmissionCoordinator {
    /// Create new transmission coordinator with all features
    pub fn new(config: TransmitConfig) -> Result<Self> {
        info!("Creating transmission coordinator with {:?} modulation", config.modulation);
        
        // Create modulation configuration
        let mod_config = ModulationConfig::new(
            config.sample_rate,
            config.symbol_rate,
            config.center_freq,
        )?;
        
        // Create modulator based on type
        let modulator: Box<dyn Modulator> = match config.modulation {
            ModulationType::Bpsk => Box::new(BpskModulator::new(mod_config)?),
            ModulationType::Fsk => Box::new(FskModulator::new(mod_config)?),
            ModulationType::Afsk => {
                // Use default AFSK configuration for Bell 202
                let afsk_config = AfskConfig::bell_202();
                Box::new(AfskModulator::new(mod_config, afsk_config)?)
            },
            ModulationType::Psk4 => {
                let psk_config = PskConfig::qpsk();
                Box::new(PskModulator::new(mod_config, psk_config)?)
            },
            ModulationType::Psk8 => {
                let psk_config = PskConfig::psk8();
                Box::new(PskModulator::new(mod_config, psk_config)?)
            },
            ModulationType::Qam16 => {
                let qam_config = QamConfig::qam16();
                Box::new(QamModulator::new(mod_config, qam_config)?)
            },
            ModulationType::Qam64 => {
                let qam_config = QamConfig::qam64();
                Box::new(QamModulator::new(mod_config, qam_config)?)
            },
            ModulationType::Ofdm64 => {
                let ofdm_config = OfdmConfig::amateur_radio_64();
                Box::new(OfdmModulator::new(mod_config, ofdm_config)?)
            },
            ModulationType::Ofdm128 => {
                let ofdm_config = OfdmConfig::robust_128();
                Box::new(OfdmModulator::new(mod_config, ofdm_config)?)
            },
            ModulationType::Chaos => {
                let chaos_config = ChaosConfig::default();
                Box::new(ChaosModulator::new(mod_config, chaos_config))
            },
            ModulationType::FreqHop => {
                let hop_frequencies = vec![1000.0, 1200.0, 1400.0, 1600.0, 1800.0, 2000.0];
                Box::new(FrequencyHoppingModulator::new(mod_config, hop_frequencies, 0.1))
            },
            ModulationType::Rotating => {
                Box::new(RotatingConstellationModulator::new(mod_config, 15.0))
            },
            ModulationType::Waterfall => {
                Box::new(WaterfallModulator::new(mod_config, 500.0, WATERFALL_SWEEP_SECS))
            },
        };
        
        Ok(Self {
            config,
            modulator,
            announcement_samples: Vec::new(),
        })
    }
    
    /// Generate complete transmission with all announcements
    pub fn generate_transmission(&mut self) -> Result<Vec<Complex>> {
        let start_time = Instant::now();
        let mut all_samples = Vec::new();
        
        // 1. Generate announcements first
        self.generate_announcements()?;
        all_samples.extend_from_slice(&self.announcement_samples);
        
        // 2. Get and encode input data, then build frames.
        let frames = if let Some(ref voice_path) = self.config.voice_in {
            // Digital voice: Codec2-compress the input speech into one VOICE frame.
            let speech = read_speech_wav(voice_path)?;
            let mut codec = Codec2Voice::mode_3200();
            let encoded = codec
                .encode(&speech)
                .map_err(|e| anyhow::anyhow!("Codec2 encoding failed: {}", e))?;
            info!(
                "Codec2: {} speech samples -> {} bytes ({} bps)",
                speech.len(),
                encoded.len(),
                codec.bit_rate()
            );
            if encoded.len() > u16::MAX as usize {
                anyhow::bail!(
                    "voice clip too long for one frame ({} bytes); use a shorter clip",
                    encoded.len()
                );
            }
            vec![Frame::new(openham_frame::frame::frame_types::VOICE, 0, encoded, 0)]
        } else {
            let text = self.get_input_text()?;
            info!("Transmitting: {} characters", text.len());
            let encoded_data = self.encode_text(&text)?;
            debug!("Encoded to {} bytes using {:?}", encoded_data.len(), self.config.encoding);
            self.build_frames(&encoded_data)?
        };
        info!("Created {} frame(s)", frames.len());
        
        // 4. Modulate each frame, wrapped with a preamble + sync word so a live
        //    receiver can acquire it at an arbitrary point in the audio stream.
        for (i, frame) in frames.iter().enumerate() {
            // With --ldpc, soft-decision LDPC protect the whole frame (the
            // weak-signal path — recovers far below the noise floor). Else with
            // --fec, Reed-Solomon protect it (survives byte bursts). Otherwise
            // send the frame as-is. The receiver auto-detects all three.
            let serialized = if self.config.ldpc {
                openham_frame::ldpc::ldpc_encode(&frame.to_bytes(), openham_frame::ldpc::DEFAULT_CODE)
            } else if self.config.fec {
                openham_frame::fec::rs_encode(&frame.to_bytes(), openham_frame::fec::DEFAULT_ECC)
            } else {
                frame.to_bytes()
            };
            let frame_bytes = add_preamble_sync(&serialized);
            let mut frame_samples = Vec::new();
            
            // Add inter-frame spacing for multiple frames
            if i > 0 {
                let spacing_samples = (self.config.sample_rate * 0.5) as usize;
                frame_samples.resize(spacing_samples, Complex::new(0.0, 0.0));
            }
            
            self.modulator.modulate(&frame_bytes, &mut frame_samples)?;
            let frame_sample_count = frame_samples.len();
            all_samples.extend(frame_samples);
            debug!("Modulated frame {} with {} samples", i, frame_sample_count);
        }
        
        // 5. Add padding silence
        let padding_samples = (self.config.sample_rate * self.config.padding) as usize;
        all_samples.resize(all_samples.len() + padding_samples, Complex::new(0.0, 0.0));
        
        // 6. Apply power scaling
        if self.config.power != 1.0 {
            for sample in &mut all_samples {
                *sample = Complex::new(sample.real * self.config.power, sample.imag * self.config.power);
            }
        }
        
        let elapsed = start_time.elapsed();
        info!("Complete transmission generated in {:?}: {} samples total", 
              elapsed, all_samples.len());
        
        Ok(all_samples)
    }
    
    /// Generate announcements (pink noise, CW, voice)
    fn generate_announcements(&mut self) -> Result<()> {
        self.announcement_samples.clear();
        
        // Pink noise burst for squelch triggering
        if self.config.pink_noise {
            let pink_samples = self.generate_pink_noise()?;
            self.announcement_samples.extend(pink_samples);
            info!("Added pink noise burst: {} samples", self.announcement_samples.len());
        }
        
        // CW preamble
        if self.config.cw_preamble {
            let cw_samples = self.generate_cw_preamble()?;
            self.announcement_samples.extend(cw_samples);
            info!("Added CW preamble");
        }
        
        // Voice announcement
        if self.config.voice_announce {
            if let Some(voice_samples) = self.generate_voice_announcement()? {
                self.announcement_samples.extend(voice_samples);
                info!("Added voice announcement");
            }
        }
        
        Ok(())
    }
    
    /// Generate pink noise burst
    fn generate_pink_noise(&self) -> Result<Vec<Complex>> {
        let samples_count = (self.config.sample_rate * self.config.pink_noise_duration) as usize;
        let mut samples = Vec::with_capacity(samples_count);
        
        // Simple pink noise approximation using multiple octaves
        use rand::Rng;
        let mut rng = rand::thread_rng();
        
        for _ in 0..samples_count {
            let mut pink = 0.0;
            
            // Add multiple octaves with decreasing amplitude
            for octave in 0..6 {
                let white: f64 = rng.gen_range(-1.0..1.0);
                let amplitude = 1.0 / (2.0_f64.powi(octave));
                pink += white * amplitude;
            }
            
            pink *= 0.1; // Scale down
            samples.push(Complex::new(pink, 0.0));
        }
        
        Ok(samples)
    }
    
    /// Generate CW preamble
    fn generate_cw_preamble(&self) -> Result<Vec<Complex>> {
        let cw_config = CwConfig::new(self.config.cw_wpm, self.config.cw_freq, self.config.sample_rate);
        let cw_gen = CwGenerator::new(cw_config);
        
        let preamble_text = self.config.cw_text.clone()
            .unwrap_or_else(|| format!("DE {} ", self.config.callsign));
        
        let audio_samples = cw_gen.generate_cw_audio(&preamble_text);
        Ok(audio_samples.into_iter()
            .map(|s| Complex::new(s as f64, 0.0))
            .collect())
    }
    
    /// Generate voice announcement
    fn generate_voice_announcement(&self) -> Result<Option<Vec<Complex>>> {
        if let Some(ref voice_file) = self.config.voice_file {
            match self.read_audio_file(voice_file) {
                Ok(samples) => Ok(Some(samples)),
                Err(e) => {
                    warn!("Could not load voice file {:?}: {}", voice_file, e);
                    Ok(None)
                }
            }
        } else {
            Ok(None)
        }
    }
    
    /// Read audio file
    fn read_audio_file(&self, path: &PathBuf) -> Result<Vec<Complex>> {
        let mut reader = hound::WavReader::open(path)
            .with_context(|| format!("Failed to open audio file: {:?}", path))?;
        
        let samples: Result<Vec<_>, _> = reader.samples::<i16>().collect();
        let samples = samples.with_context(|| "Failed to read audio samples")?;
        
        Ok(samples.into_iter()
            .map(|s| Complex::new(s as f64 / 32767.0, 0.0))
            .collect())
    }
    
    /// Get input text from configuration
    fn get_input_text(&self) -> Result<String> {
        if let Some(ref text) = self.config.text {
            Ok(text.clone())
        } else if let Some(ref file) = self.config.file {
            std::fs::read_to_string(file)
                .with_context(|| format!("Failed to read input file: {:?}", file))
        } else {
            Ok(format!("Hello from {} using OpenHam", self.config.callsign))
        }
    }
    
    /// Encode text using specified encoding
    fn encode_text(&self, text: &str) -> Result<Vec<u8>> {
        match self.config.encoding {
            EncodingType::Raw => Ok(text.as_bytes().to_vec()),
            EncodingType::Huffman => {
                let mut codec = HuffmanCodec::new_english();
                codec.encode(text).map_err(|e| anyhow::anyhow!("Huffman encoding failed: {}", e))
            },
            EncodingType::Ascii => {
                if text.is_ascii() {
                    Ok(text.as_bytes().to_vec())
                } else {
                    anyhow::bail!("Text contains non-ASCII characters")
                }
            },
            EncodingType::Utf8 => Ok(text.as_bytes().to_vec()),
        }
    }
    
    /// Build frames from encoded data with optional fragmentation
    fn build_frames(&self, data: &[u8]) -> Result<Vec<Frame>> {
        if self.config.fragment && data.len() > self.config.fragment_size {
            let mut frames = Vec::new();
            let mut sequence = 0u16;
            
            for chunk in data.chunks(self.config.fragment_size) {
                let mut flags = 0u8;
                if sequence == 0 {
                    flags |= 0x01; // First fragment
                }
                
                let frame = match self.config.frame_type {
                    FrameType::Standard => Frame::new(1, sequence, chunk.to_vec(), flags),
                    FrameType::Multimedia => {
                        let multimedia_frame = MultimediaFrame::create_binary_frame(
                            "payload.bin".to_string(),
                            chunk,
                            self.config.callsign.clone(),
                            self.config.compress,
                        ).map_err(|e| anyhow::anyhow!(e.to_string()))?;

                        let serialized = multimedia_frame.to_bytes()
                            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
                        Frame::new(2, sequence, serialized, flags)
                    },
                    FrameType::Beacon => Frame::new(3, sequence, chunk.to_vec(), flags | 0x80),
                    FrameType::Emergency => Frame::new(4, sequence, chunk.to_vec(), flags | 0x40),
                };
                
                frames.push(frame);
                sequence += 1;
            }
            
            // Mark last frame
            if let Some(last_frame) = frames.last_mut() {
                let mut new_flags = last_frame.header.flags | 0x02; // Last fragment
                let new_frame = Frame::new(
                    last_frame.header.frame_type,
                    last_frame.header.sequence,
                    last_frame.payload.clone(),
                    new_flags
                );
                *last_frame = new_frame;
            }
            
            Ok(frames)
        } else {
            // Single frame
            let frame = match self.config.frame_type {
                FrameType::Standard => Frame::new(1, 0, data.to_vec(), 0),
                FrameType::Multimedia => {
                    let multimedia_frame = MultimediaFrame::create_binary_frame(
                        "payload.bin".to_string(),
                        data,
                        self.config.callsign.clone(),
                        self.config.compress,
                    ).map_err(|e| anyhow::anyhow!(e.to_string()))?;

                    let serialized = multimedia_frame.to_bytes()
                        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
                    Frame::new(2, 0, serialized, 0)
                },
                FrameType::Beacon => Frame::new(3, 0, data.to_vec(), 0x80),
                FrameType::Emergency => Frame::new(4, 0, data.to_vec(), 0x40),
            };
            
            Ok(vec![frame])
        }
    }
}

/// Reception coordinator with auto-detection and multiple demodulators
pub struct ReceptionCoordinator {
    config: ReceiveConfig,
    demodulators: Vec<(String, Box<dyn Demodulator>)>,
}

impl ReceptionCoordinator {
    /// Create new reception coordinator
    pub fn new(config: ReceiveConfig) -> Result<Self> {
        info!("Creating reception coordinator");
        
        let mod_config = ModulationConfig::new(
            config.sample_rate,
            config.symbol_rate,
            config.center_freq,
        )?;
        
        let mut demodulators: Vec<(String, Box<dyn Demodulator>)> = Vec::new();
        
        if config.modulation == "auto" || config.all_modes {
            // Auto-detect over the modes that actually acquire and decode a live
            // transmission. psk4/ofdm64 are omitted: they are not robust to an
            // arbitrary-offset live stream and add per-cycle cost; decode them by
            // naming the mode explicitly (-m psk4 / -m ofdm64).
            demodulators.push(("BPSK".to_string(), Box::new(BpskDemodulator::new(mod_config.clone())?)));
            demodulators.push(("FSK".to_string(), Box::new(FskDemodulator::new(mod_config.clone())?)));
            // AFSK (Bell-202: 1200 baud, must match the transmitter)
            let afsk_config = AfskConfig::bell_202();
            demodulators.push(("AFSK".to_string(), Box::new(AfskDemodulator::new(mod_config.clone(), afsk_config)?)));

            info!("Auto-detection mode: {} demodulators active", demodulators.len());
        } else {
            // Single demodulator based on specified type
            let demodulator: Box<dyn Demodulator> = match config.modulation.as_str() {
                "bpsk" => Box::new(BpskDemodulator::new(mod_config)?),
                "fsk" => Box::new(FskDemodulator::new(mod_config)?),
                "afsk" => {
                    // Bell-202: 1200 baud, must match the transmitter.
                    let afsk_config = AfskConfig::bell_202();
                    Box::new(AfskDemodulator::new(mod_config, afsk_config)?)
                },
                "psk4" => {
                    let psk_config = PskConfig::qpsk();
                    Box::new(PskDemodulator::new(mod_config, psk_config)?)
                },
                "psk8" => {
                    let psk_config = PskConfig::psk8();
                    Box::new(PskDemodulator::new(mod_config, psk_config)?)
                },
                "qam16" => {
                    let qam_config = QamConfig::qam16();
                    Box::new(QamDemodulator::new(mod_config, qam_config)?)
                },
                "qam64" => {
                    let qam_config = QamConfig::qam64();
                    Box::new(QamDemodulator::new(mod_config, qam_config)?)
                },
                "ofdm64" => {
                    let ofdm_config = OfdmConfig::amateur_radio_64();
                    Box::new(OfdmDemodulator::new(mod_config, ofdm_config)?)
                },
                // Experimental encoders (must match the transmitter's parameters).
                "chaos" => {
                    Box::new(ChaosDemodulator::new(mod_config, ChaosConfig::default()))
                },
                "freq-hop" => {
                    let hop_frequencies = vec![1000.0, 1200.0, 1400.0, 1600.0, 1800.0, 2000.0];
                    Box::new(FrequencyHoppingDemodulator::new(mod_config, hop_frequencies, 0.1))
                },
                "rotating" => {
                    Box::new(RotatingConstellationDemodulator::new(mod_config, 15.0))
                },
                "waterfall" => {
                    Box::new(WaterfallDemodulator::new(mod_config, 500.0, WATERFALL_SWEEP_SECS))
                },
                "ofdm128" => {
                    let ofdm_config = OfdmConfig::robust_128();
                    Box::new(OfdmDemodulator::new(mod_config, ofdm_config)?)
                },
                _ => anyhow::bail!(
                    "Unsupported modulation: '{}'. Try one of: bpsk, fsk, afsk, psk4, psk8, \
                     qam16, qam64, ofdm64, ofdm128, chaos, freq-hop, rotating, waterfall, or auto.",
                    config.modulation
                ),
            };
            demodulators.push((config.modulation.clone(), demodulator));
        }
        
        Ok(Self {
            config,
            demodulators,
        })
    }
    
    /// Receive and decode from samples. Also reports whether a transmission was
    /// detected (sync word present) even when no frame could be decoded, so a
    /// monitor can show weak/undecodable activity.
    pub fn receive(&mut self, samples: &[Complex]) -> Result<ReceiveOutcome> {
        let mut messages = Vec::new();
        let mut sync_seen = false;
        let mut best_quality = SignalQuality::default();

        info!("Processing {} samples with {} demodulators", samples.len(), self.demodulators.len());

        let encoding = self.config.encoding;

        // Try each demodulator
        for (name, demodulator) in &mut self.demodulators {
            let mut demod_bytes = Vec::new();

            match demodulator.demodulate(samples, &mut demod_bytes) {
                Ok(()) if !demod_bytes.is_empty() => {
                    debug!("{} demodulator produced {} bytes", name, demod_bytes.len());

                    // Acquire frames from the demodulated bit stream: correlate
                    // the sync word at every bit offset, so a transmission that
                    // started anywhere in the capture is located.
                    let bit_stream = bytes_to_bits(&demod_bytes);
                    let acq = Acquisition::new();
                    let mut frames = acq.find_frames(&bit_stream);
                    // Weak-signal fallback: if no plain/RS frame decoded and the
                    // demodulator offers soft output (bpsk), try soft-decision
                    // LDPC — this recovers frames far below the noise floor.
                    if frames.is_empty() {
                        if let Some((hard_bits, soft)) = demodulator.demodulate_soft(samples) {
                            frames = acq.find_ldpc_frames_soft(&hard_bits, &soft);
                        }
                    }
                    debug!("{} acquired {} frame(s)", name, frames.len());

                    if frames.is_empty() {
                        // No decodable frame, but a sync word may still be
                        // present (a transmission too weak to decode).
                        if acq.sync_present(&bit_stream) {
                            sync_seen = true;
                            let q = demodulator.signal_quality();
                            if q.snr_db > best_quality.snr_db {
                                best_quality = q;
                            }
                        }
                    } else {
                        for frame in frames {
                            // Voice frames carry Codec2 bytes, not text; keep the
                            // raw payload so the caller can decode it to audio.
                            let is_voice = frame.header.frame_type
                                == openham_frame::frame::frame_types::VOICE;
                            let text = if is_voice {
                                format!("[voice: {} bytes Codec2]", frame.payload.len())
                            } else {
                                Self::decode_payload(
                                    &frame.payload,
                                    frame.header.frame_type,
                                    encoding,
                                )?
                            };
                            let quality = demodulator.signal_quality();
                            messages.push(DecodedMessage {
                                modulation: name.clone(),
                                text,
                                frame_type: frame.header.frame_type,
                                sequence: frame.header.sequence,
                                raw_payload: frame.payload,
                                signal_quality: quality,
                                timestamp: std::time::SystemTime::now(),
                            });
                        }
                    }
                },
                Ok(()) => {
                    debug!("{} demodulator produced no bytes", name);
                },
                Err(e) => {
                    debug!("{} demodulator failed: {}", name, e);
                }
            }
        }

        Ok(ReceiveOutcome {
            messages,
            sync_seen,
            best_quality,
        })
    }
    
    /// Decode frame payload based on frame type and the configured text encoding.
    fn decode_payload(data: &[u8], frame_type: u8, encoding: EncodingType) -> Result<String> {
        match frame_type {
            2 => {
                // Multimedia frame
                match MultimediaFrame::from_bytes(data) {
                    Ok(multimedia_frame) => {
                        let payload = multimedia_frame
                            .decompress_payload()
                            .unwrap_or_else(|_| multimedia_frame.payload.clone());
                        if let Ok(text) = String::from_utf8(payload) {
                            return Ok(format!("[MULTIMEDIA] {}", text));
                        }
                    },
                    Err(e) => debug!("Multimedia frame decode failed: {}", e),
                }
            },
            3 => {
                // Beacon frame
                if let Ok(text) = String::from_utf8(data.to_vec()) {
                    return Ok(format!("[BEACON] {}", text));
                }
            },
            4 => {
                // Emergency frame
                if let Ok(text) = String::from_utf8(data.to_vec()) {
                    return Ok(format!("[EMERGENCY] {}", text));
                }
            },
            _ => {
                // Standard frame - try different decodings
            }
        }
        
        // Standard frame: decode with the configured text encoding (it must
        // match the transmitter). Only Huffman is compressed; the others are
        // plain UTF-8 text.
        match encoding {
            EncodingType::Huffman => {
                let mut huffman = HuffmanCodec::new_english();
                if let Ok(text) = huffman.decode(data) {
                    return Ok(text);
                }
            }
            EncodingType::Raw | EncodingType::Ascii | EncodingType::Utf8 => {
                if let Ok(text) = String::from_utf8(data.to_vec()) {
                    return Ok(text);
                }
            }
        }

        // Fallback to hex representation
        Ok(format!("HEX:{}", data.iter().map(|b| format!("{:02x}", b)).collect::<String>()))
    }
}

/// Decoded message with metadata
#[derive(Debug, Clone)]
pub struct DecodedMessage {
    pub modulation: String,
    pub text: String,
    pub frame_type: u8,
    pub sequence: u16,
    /// Raw frame payload (Codec2 bytes for voice frames, else the encoded text).
    pub raw_payload: Vec<u8>,
    pub signal_quality: SignalQuality,
    pub timestamp: std::time::SystemTime,
}

/// Result of a receive pass: any fully decoded messages, plus a "transmission
/// detected but undecodable" signal for the activity monitor.
#[derive(Debug, Clone, Default)]
pub struct ReceiveOutcome {
    /// Frames that decoded into messages.
    pub messages: Vec<DecodedMessage>,
    /// A sync word was found but no frame decoded (a transmission is present
    /// but too weak/corrupt to recover).
    pub sync_seen: bool,
    /// Best signal quality observed across demodulators on this pass.
    pub best_quality: SignalQuality,
}

/// Interactive transmit: read a message per line from stdin and play each to the
/// sound card. A keyboard-QSO counterpart to `listen`.
fn run_interactive_tx(config: &TransmitConfig) -> Result<()> {
    use std::io::{BufRead, Write};
    let dev = config.device.as_deref().unwrap_or("default output");
    println!(
        "Interactive transmit — {:?} @ {} baud to '{}'.",
        config.modulation, config.symbol_rate, dev
    );
    println!("Type a message and press Enter to send; empty line or Ctrl-D to quit.");

    let stdin = std::io::stdin();
    loop {
        print!("tx> ");
        std::io::stdout().flush().ok();
        let mut line = String::new();
        if stdin.lock().read_line(&mut line)? == 0 {
            break; // EOF (Ctrl-D)
        }
        let text = line.trim_end_matches(['\n', '\r']).to_string();
        if text.is_empty() {
            break;
        }

        let mut cfg = config.clone();
        cfg.text = Some(text);
        cfg.interactive = false;
        let mut coordinator = TransmissionCoordinator::new(cfg)?;
        let samples = coordinator.generate_transmission()?;
        let audio: Vec<f32> = samples.iter().map(|s| s.real as f32).collect();
        println!("  ▶ transmitting {} samples...", audio.len());
        openham_tools::audio::play_real_samples(&audio, config.sample_rate as u32, config.device.as_deref())?;
    }
    println!("Interactive transmit ended.");
    Ok(())
}

/// Write audio samples to WAV file
fn write_wav_file(samples: &[Complex], path: &PathBuf, sample_rate: f64) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: sample_rate as u32,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    
    let mut writer = hound::WavWriter::create(path, spec)
        .with_context(|| format!("Failed to create WAV file: {:?}", path))?;

    // Scale the whole buffer down if it would clip. Scaling signal and noise
    // together preserves the SNR, whereas hard clipping (the old behaviour)
    // destroys a low --snr-db signal at the source rather than testing the noise.
    let peak = samples.iter().map(|s| s.real.abs()).fold(0.0f64, f64::max);
    let scale = if peak > 1.0 { 0.999 / peak } else { 1.0 };
    for sample in samples {
        let amplitude = (sample.real * scale * 32767.0).clamp(-32767.0, 32767.0) as i16;
        writer.write_sample(amplitude)?;
    }
    
    writer.finalize()?;
    info!("Wrote {} samples to {:?}", samples.len(), path);
    Ok(())
}

/// Read audio samples from WAV file
fn read_wav_file(path: &PathBuf) -> Result<Vec<Complex>> {
    let mut reader = hound::WavReader::open(path)
        .with_context(|| format!("Failed to open WAV file: {:?}", path))?;
    
    let samples: Result<Vec<_>, _> = reader.samples::<i16>().collect();
    let samples = samples.with_context(|| "Failed to read audio samples")?;
    
    info!("Read {} samples from {:?}", samples.len(), path);
    Ok(samples.into_iter()
        .map(|s| Complex::new(s as f64 / 32767.0, 0.0))
        .collect())
}

/// Linear-interpolation resampler from `from` Hz to `to` Hz.
fn resample_linear(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let ratio = to as f64 / from as f64;
    let out_len = ((input.len() as f64) * ratio) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src = i as f64 / ratio;
        let i0 = src.floor() as usize;
        let frac = (src - i0 as f64) as f32;
        let s0 = input.get(i0).copied().unwrap_or(0.0);
        let s1 = input.get(i0 + 1).copied().unwrap_or(s0);
        out.push(s0 + (s1 - s0) * frac);
    }
    out
}

/// Read a speech WAV (any sample rate / channel count) as 8 kHz mono f32 in
/// [-1, 1] — the format Codec2 expects.
fn read_speech_wav(path: &PathBuf) -> Result<Vec<f32>> {
    let mut reader = hound::WavReader::open(path)
        .with_context(|| format!("Failed to open voice WAV: {:?}", path))?;
    let spec = reader.spec();
    let ch = spec.channels.max(1) as usize;
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Int => {
            let max = ((1i64 << (spec.bits_per_sample - 1)) - 1) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 / max).unwrap_or(0.0))
                .collect()
        }
        hound::SampleFormat::Float => {
            reader.samples::<f32>().map(|s| s.unwrap_or(0.0)).collect()
        }
    };
    // Downmix to mono.
    let mono: Vec<f32> = if ch <= 1 {
        raw
    } else {
        raw.chunks(ch).map(|c| c.iter().sum::<f32>() / ch as f32).collect()
    };
    Ok(resample_linear(&mono, spec.sample_rate, 8000))
}

/// Write 8 kHz mono speech samples as a 16-bit WAV.
fn write_speech_wav(samples: &[f32], path: &PathBuf) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 8000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec)
        .with_context(|| format!("Failed to create voice WAV: {:?}", path))?;
    for &s in samples {
        writer.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)?;
    }
    writer.finalize()?;
    Ok(())
}

/// Generate test signals
fn generate_test_signal(config: &GenerateConfig) -> Result<Vec<Complex>> {
    let samples_count = (config.sample_rate * config.duration) as usize;
    let mut samples = Vec::with_capacity(samples_count);
    
    info!("Generating {:?} test signal: {} samples", config.signal, samples_count);
    
    match config.signal {
        SignalType::Sine => {
            let omega = 2.0 * std::f64::consts::PI * config.frequency / config.sample_rate;
            for i in 0..samples_count {
                let phase = omega * i as f64;
                let amplitude = config.amplitude;
                samples.push(Complex::new(amplitude * phase.cos(), amplitude * phase.sin()));
            }
        },
        SignalType::Noise => {
            use rand::Rng;
            let mut rng = rand::thread_rng();
            for _ in 0..samples_count {
                let real: f64 = rng.gen_range(-config.amplitude..config.amplitude);
                let imag: f64 = rng.gen_range(-config.amplitude..config.amplitude);
                samples.push(Complex::new(real, imag));
            }
        },
        SignalType::TwoTone => {
            let omega1 = 2.0 * std::f64::consts::PI * config.frequency / config.sample_rate;
            let omega2 = 2.0 * std::f64::consts::PI * (config.frequency + 500.0) / config.sample_rate;
            for i in 0..samples_count {
                let phase1 = omega1 * i as f64;
                let phase2 = omega2 * i as f64;
                let amplitude = config.amplitude * 0.5;
                let real = amplitude * (phase1.cos() + phase2.cos());
                samples.push(Complex::new(real, 0.0));
            }
        },
        SignalType::Sweep => {
            let start_freq = config.frequency;
            let end_freq = config.frequency + 1000.0;
            let freq_step = (end_freq - start_freq) / samples_count as f64;
            let mut phase = 0.0;
            
            for i in 0..samples_count {
                let freq = start_freq + freq_step * i as f64;
                let omega = 2.0 * std::f64::consts::PI * freq / config.sample_rate;
                phase += omega;
                let amplitude = config.amplitude;
                samples.push(Complex::new(amplitude * phase.cos(), amplitude * phase.sin()));
            }
        },
        SignalType::Chirp => {
            let start_freq = config.frequency;
            let end_freq = config.frequency + 2000.0;
            let beta = (end_freq - start_freq) / config.duration;
            
            for i in 0..samples_count {
                let t = i as f64 / config.sample_rate;
                let freq = start_freq + beta * t;
                let phase = 2.0 * std::f64::consts::PI * freq * t;
                let amplitude = config.amplitude;
                samples.push(Complex::new(amplitude * phase.cos(), amplitude * phase.sin()));
            }
        },
        SignalType::TestPattern => {
            // Generate alternating high/low pattern
            let pattern_freq = config.frequency;
            let omega = 2.0 * std::f64::consts::PI * pattern_freq / config.sample_rate;
            for i in 0..samples_count {
                let phase = omega * i as f64;
                let bit = if phase.sin() > 0.0 { 1.0 } else { -1.0 };
                let amplitude = config.amplitude;
                samples.push(Complex::new(amplitude * bit, 0.0));
            }
        },
        SignalType::Morse => {
            // Generate "CQ CQ DE TEST" in Morse
            let cw_config = CwConfig::new(20, config.frequency, config.sample_rate);
            let cw_gen = CwGenerator::new(cw_config);
            let morse_text = "CQ CQ DE TEST";
            let audio_samples = cw_gen.generate_cw_audio(morse_text);
            
            samples = audio_samples.into_iter()
                .map(|s| Complex::new(s as f64 * config.amplitude, 0.0))
                .collect();
        },
    }
    
    Ok(samples)
}

/// Show system information and capabilities
fn show_info(config: &InfoConfig) {
    if config.all || config.modulations {
        println!("\n=== Supported Modulation Schemes ===");
        println!("Standard:");
        println!("  • AFSK     - Audio Frequency Shift Keying");
        println!("  • BPSK     - Binary Phase Shift Keying");
        println!("  • FSK      - Frequency Shift Keying");
        println!("  • PSK4     - 4-Phase Shift Keying");
        println!("  • PSK8     - 8-Phase Shift Keying");
        println!("  • QAM16    - 16-Quadrature Amplitude Modulation");
        println!("  • QAM64    - 64-Quadrature Amplitude Modulation");
        println!("  • OFDM64   - 64-subcarrier OFDM");
        println!("  • OFDM128  - 128-subcarrier OFDM");
        println!("\nExperimental:");
        println!("  • Chaos    - Chaos-based spread spectrum");
        println!("  • FreqHop  - Frequency hopping");
        println!("  • Rotating - Rotating constellation");
        println!("  • Waterfall- Waterfall encoding");
    }
    
    if config.all || config.frames {
        println!("\n=== Frame Types ===");
        println!("  • Standard   - Basic frame format");
        println!("  • Multimedia - Compressed multimedia frames");
        println!("  • Beacon     - Beacon/identification frames");
        println!("  • Emergency  - Emergency priority frames");
    }
    
    if config.all || config.encodings {
        println!("\n=== Text Encodings ===");
        println!("  • Raw      - Raw binary data");
        println!("  • Huffman  - Huffman compression");
        println!("  • ASCII    - ASCII text encoding");
        println!("  • UTF8     - UTF-8 text encoding");
    }
    
    if config.all {
        println!("\n=== Announcement Features ===");
        println!("  • Pink noise burst for squelch triggering");
        println!("  • CW preambles with configurable speed and frequency");
        println!("  • Voice announcements from audio files");
        println!("  • Frame fragmentation for large messages");
        println!("  • Auto-detection and multi-mode reception");
        
        println!("\n=== File Formats ===");
        println!("  • Input/Output: WAV files (16-bit, mono)");
        println!("  • Configuration: JSON/TOML files");
        println!("  • Text output: UTF-8 text files");
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    
    // Initialize logging based on verbosity
    let log_level = if cli.debug {
        tracing::Level::DEBUG
    } else if cli.verbose {
        tracing::Level::INFO
    } else {
        tracing::Level::WARN
    };
    
    tracing_subscriber::fmt()
        .with_max_level(log_level)
        .with_target(false)
        .with_thread_ids(false)
        .with_file(false)
        .with_line_number(false)
        .init();
    
    info!("OpenHam unified digital modes tool starting");
    
    // Load configuration file if specified
    if let Some(config_path) = &cli.config {
        if config_path.exists() {
            info!("Loading configuration from {:?}", config_path);
            // TODO: Implement configuration file loading
        } else {
            warn!("Configuration file {:?} not found", config_path);
        }
    }
    
    match cli.command {
        Commands::Tx(config) => {
            info!("Starting transmission with {:?} modulation", config.modulation);

            if config.interactive {
                run_interactive_tx(&config)?;
                return Ok(());
            }

            let mut coordinator = TransmissionCoordinator::new(config.clone())?;
            let mut samples = coordinator.generate_transmission()?;

            if let Some(snr_db) = config.snr_db {
                use openham_core::channel::add_awgn_real_snr;
                use rand::SeedableRng;
                let mut rng = rand::rngs::StdRng::seed_from_u64(0xC0FFEE);
                add_awgn_real_snr(&mut samples, snr_db, &mut rng);
                info!("Added AWGN at {snr_db} dB SNR");
            }

            if config.output.is_none() && !config.play {
                anyhow::bail!("nothing to do: provide -o/--output to save a WAV and/or --play to the sound card");
            }

            if let Some(ref path) = config.output {
                write_wav_file(&samples, path, config.sample_rate)?;
                println!("✓ Wrote {} samples to {:?}", samples.len(), path);
            }

            if config.play {
                let dev = config.device.as_deref().unwrap_or("default output");
                println!("▶ Playing {} samples to '{}'...", samples.len(), dev);
                let audio: Vec<f32> = samples.iter().map(|s| s.real as f32).collect();
                openham_tools::audio::play_real_samples(&audio, config.sample_rate as u32, config.device.as_deref())?;
                println!("✓ Playback complete");
            }
        },

        Commands::Rx(config) => {
            info!("Starting reception from {:?}", config.input);
            
            let samples = read_wav_file(&config.input)?;
            let mut coordinator = ReceptionCoordinator::new(config.clone())?;
            let messages = coordinator.receive(&samples)?.messages;

            if messages.is_empty() {
                println!("No messages decoded");
            } else {
                println!("✓ Decoded {} message(s):", messages.len());
                for (i, message) in messages.iter().enumerate() {
                    println!("\nMessage {} ({}): SNR: {:.1} dB, EVM: {:.1}%",
                             i + 1, message.modulation, 
                             message.signal_quality.snr_db,
                             message.signal_quality.evm_percent);
                    println!("  {}", message.text);
                }
                
                if let Some(ref output) = config.output {
                    let all_text = messages.iter()
                        .map(|m| format!("{}: {}", m.modulation, m.text))
                        .collect::<Vec<_>>()
                        .join("\n");
                    std::fs::write(output, all_text)?;
                    println!("✓ Decoded text written to {:?}", output);
                }

                // Codec2-decode any voice frames to a speech WAV.
                if let Some(ref voice_out) = config.voice_out {
                    let voice_type = openham_frame::frame::frame_types::VOICE;
                    let mut speech: Vec<f32> = Vec::new();
                    let mut codec = Codec2Voice::mode_3200();
                    for m in messages.iter().filter(|m| m.frame_type == voice_type) {
                        match codec.decode(&m.raw_payload) {
                            Ok(s) => speech.extend(s),
                            Err(e) => warn!("Codec2 decode failed: {}", e),
                        }
                    }
                    if speech.is_empty() {
                        println!("No voice frames to write to {:?}", voice_out);
                    } else {
                        write_speech_wav(&speech, voice_out)?;
                        println!(
                            "✓ Decoded {} voice samples ({:.1} s) written to {:?}",
                            speech.len(),
                            speech.len() as f64 / 8000.0,
                            voice_out
                        );
                    }
                }
            }
        },
        
        Commands::Listen(config) => {
            if config.list_devices {
                openham_tools::audio::list_devices()?;
                return Ok(());
            }

            // Reuse the receive pipeline (demodulate -> acquire frames).
            let rx_config = ReceiveConfig {
                input: std::path::PathBuf::from("live"),
                output: None,
                voice_out: None,
                modulation: config.modulation.clone(),
                encoding: config.encoding,
                sample_rate: config.sample_rate,
                center_freq: config.center_freq,
                symbol_rate: config.symbol_rate,
                auto_detect: config.auto_detect,
                threshold: 0.3,
                all_modes: config.auto_detect || config.modulation == "auto",
            };
            let mut coordinator = ReceptionCoordinator::new(rx_config)?;

            let capture =
                openham_tools::audio::LiveCapture::start(config.sample_rate as u32, Some(config.input.as_str()))?;
            println!(
                "● Listening on '{}' @ {:.0} Hz, mode={} — press Ctrl-C to stop",
                capture.device_name, config.sample_rate, config.modulation
            );

            // Continuous decode. Each captured chunk is gated by signal presence:
            // accumulate only while a signal is present, decode the window, and
            // reset it on a successful decode OR after a short silence gap between
            // transmissions. This keeps the processed window down to ~one
            // transmission so decoding stays real-time and doesn't fall behind on
            // a busy band (the previous version grew the window whenever nothing
            // decoded, which lagged and dropped later transmissions).
            let max_samples = (config.sample_rate * 3.0) as usize;
            let mut rolling: Vec<Complex> = Vec::new();
            let mut silence = 0u32;
            // For --monitor: show the "signal present but undecodable" indicator
            // at most once per burst (reset when the band goes quiet).
            let mut partial_shown = false;

            loop {
                std::thread::sleep(std::time::Duration::from_millis(250));
                let new = capture.take();
                if new.is_empty() {
                    continue;
                }

                let chunk_rms = (new.iter().map(|s| (*s as f64) * (*s as f64)).sum::<f64>()
                    / new.len() as f64)
                    .sqrt();
                debug!("chunk rms={:.4}, window {} samples", chunk_rms, rolling.len());

                if chunk_rms < config.squelch {
                    // Quiet chunk — a gap between transmissions. Reset after a
                    // brief hangover so the next transmission decodes fresh.
                    silence += 1;
                    if silence >= 2 {
                        rolling.clear();
                        partial_shown = false;
                    }
                    continue;
                }
                silence = 0;

                rolling.extend(new.iter().map(|s| Complex::new(*s as f64, 0.0)));
                if rolling.len() > max_samples {
                    let drop = rolling.len() - max_samples;
                    rolling.drain(0..drop);
                }

                let outcome = coordinator.receive(&rolling)?;
                if !outcome.messages.is_empty() {
                    for m in &outcome.messages {
                        let now = chrono::Local::now().format("%H:%M:%S");
                        println!(
                            "[{now}] {:>6} | SNR {:5.1} dB EVM {:4.1}% | {}",
                            m.modulation,
                            m.signal_quality.snr_db,
                            m.signal_quality.evm_percent,
                            m.text
                        );
                    }
                    rolling.clear();
                    partial_shown = false;
                } else if config.monitor && outcome.sync_seen && !partial_shown {
                    // A transmission is present (sync word found) but no frame
                    // decoded — someone is sending, reception too weak/corrupt.
                    let now = chrono::Local::now().format("%H:%M:%S");
                    println!(
                        "[{now}] {:>6} | SNR {:5.1} dB | ◌ receiving — too weak to decode",
                        "signal", outcome.best_quality.snr_db
                    );
                    partial_shown = true;
                }
            }
        },
        
        Commands::Analyze(config) => {
            let samples = read_wav_file(&config.input)?;
            let n = samples.len();
            if n == 0 {
                anyhow::bail!("empty or unreadable audio file: {:?}", config.input);
            }
            let fs = config.sample_rate;
            let rms = (samples.iter().map(|s| s.real * s.real).sum::<f64>() / n as f64).sqrt();
            let peak = samples.iter().map(|s| s.real.abs()).fold(0.0f64, f64::max);

            // Dominant frequency: FFT the largest power-of-two window that fits.
            let mut fft_n = 1usize;
            while fft_n * 2 <= config.fft_size.min(n) {
                fft_n *= 2;
            }
            let (dominant_hz, snr_hint) = if fft_n >= 4 {
                use openham_core::fft::{FftConfig, FftProcessor};
                let mut fftp = FftProcessor::new(FftConfig::new(fft_n, fs)?)?;
                // Hann window to reduce leakage.
                let windowed: Vec<Complex> = samples[..fft_n]
                    .iter()
                    .enumerate()
                    .map(|(i, s)| {
                        let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / fft_n as f64).cos();
                        Complex::new(s.real * w, 0.0)
                    })
                    .collect();
                let mut spectrum = vec![Complex::new(0.0, 0.0); fft_n];
                fftp.fft(&windowed, &mut spectrum)?;
                let mags: Vec<f64> = spectrum[1..fft_n / 2].iter().map(|c| c.magnitude()).collect();
                let (peak_bin, peak_mag) = mags
                    .iter()
                    .enumerate()
                    .fold((0usize, 0.0f64), |(bi, bm), (i, &m)| if m > bm { (i, m) } else { (bi, bm) });
                let mean_mag = mags.iter().sum::<f64>() / mags.len().max(1) as f64;
                let freq = (peak_bin + 1) as f64 * fs / fft_n as f64;
                let ratio_db = if mean_mag > 0.0 { 20.0 * (peak_mag / mean_mag).log10() } else { 0.0 };
                (Some(freq), Some(ratio_db))
            } else {
                (None, None)
            };

            println!("Signal analysis: {:?}", config.input);
            println!("  Samples:          {n} ({:.3} s @ {:.0} Hz)", n as f64 / fs, fs);
            println!("  RMS level:        {rms:.4}  ({:.1} dBFS)", 20.0 * rms.max(1e-9).log10());
            println!("  Peak amplitude:   {peak:.4}");
            if let (Some(f), Some(db)) = (dominant_hz, snr_hint) {
                println!("  Dominant tone:    {f:.1} Hz  ({db:.1} dB above spectral mean)");
            }

            if let Some(ref out) = config.output {
                let report = format!(
                    "file: {:?}\nsamples: {n}\nduration_s: {:.3}\nsample_rate_hz: {fs}\nrms: {rms:.6}\npeak: {peak:.6}\ndominant_hz: {}\n",
                    config.input, n as f64 / fs, dominant_hz.map(|f| format!("{f:.1}")).unwrap_or_else(|| "n/a".into())
                );
                std::fs::write(out, report)?;
                println!("✓ Analysis written to {:?}", out);
            }
        },
        
        Commands::Generate(config) => {
            info!("Generating {:?} test signal", config.signal);
            
            let samples = generate_test_signal(&config)?;
            write_wav_file(&samples, &config.output, config.sample_rate)?;
            
            println!("✓ Test signal generated: {} samples written to {:?}",
                     samples.len(), config.output);
        },
        
        Commands::Info(config) => {
            show_info(&config);
        },
    }
    
    Ok(())
}