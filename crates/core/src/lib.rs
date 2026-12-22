//! fredhub-core: protocol and DSP for railroad end-of-train (EOT) telemetry.
//!
//! - [`ffsk`]: 1200 baud FFSK modem (mark 1200 Hz, space 1800 Hz)
//! - [`bch`]: the BCH(63,45) code protecting each frame
//! - [`eot`]: EOT frame layout and fields
//! - [`hot`]: HOT frame layout and fields
//! - [`dpu`]: distributed power (DPU) messages
//! - [`dpu_decoder`]: audio in, DPU messages out
//! - [`decoder`]: audio in, frames out
//! - [`carrier`]: frequency and evenness of the carrier of a frame
//! - [`iq`]: IQ -> FM-demodulated channel audio
//! - [`itc`]: ITC (220 MHz PTC radio) receiver: pi/4-DQPSK, FEC, link-layer messages

pub mod bch;
pub mod carrier;
pub mod decoder;
pub mod dpu;
pub mod dpu_decoder;
pub mod eot;
pub mod ffsk;
pub mod hot;
pub mod iq;
pub mod itc;

pub use decoder::{Config, Decoded, Decoder, Frame, Protocol, Stats};
pub use dpu::DpuFrame;
pub use dpu_decoder::{DpuDecoded, DpuDecoder};
pub use eot::EotFrame;
pub use hot::HotFrame;
