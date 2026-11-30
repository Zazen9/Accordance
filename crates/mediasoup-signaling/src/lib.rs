//! Rust port of the signaling part of mediasoup-client 3.26 (see `NOTICE`): audio send
//! and receive, and video receive.
//!
//! The port turns the mediasoup server's parameters into SDP for a WebRTC engine and back,
//! without touching the engine itself: see [`handler`] for the send and receive steps.
//! Values are `serde_json::Value`s shaped exactly like mediasoup-client's objects, so
//! results compare directly with fixtures captured from the JavaScript.

pub mod h264;
pub mod handler;
mod js;
pub mod ortc;
pub mod remote_sdp;
pub mod sdp;
pub mod sdp_utils;

pub use handler::{
    CompletedReceive, CompletedSend, Device, PreparedReceive, PreparedSend, RecvHandler,
    SendHandler,
};
pub use remote_sdp::{CodecOptions, TransportParameters};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// parameters that mediasoup-client would reject with a `TypeError`
    #[error("{0}")]
    Invalid(String),
    /// SDP that lacks something the handler needs
    #[error("{0}")]
    Sdp(String),
    #[error("{0}")]
    Unsupported(String),
}

pub type Result<T> = std::result::Result<T, Error>;
