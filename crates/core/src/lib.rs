//! fredhub-core: protocol and DSP for railroad end-of-train (EOT) telemetry.
//!
//! - [`ffsk`]: 1200 baud FFSK modem (mark 1200 Hz, space 1800 Hz)
//! - [`bch`]: the BCH(63,45) code protecting each frame
//! - [`eot`]: EOT frame layout and fields
//! - [`hot`]: HOT frame layout and fields
//! - [`decoder`]: audio in, frames out
//! - [`iq`]: IQ -> FM-demodulated channel audio

pub mod bch;
pub mod decoder;
pub mod eot;
pub mod ffsk;
pub mod hot;
pub mod iq;

pub use decoder::{Config, Decoded, Decoder, Frame, Protocol, Stats};
pub use eot::EotFrame;
pub use hot::HotFrame;
