//! Lists the recording and playout devices WebRTC's audio device module sees, in its
//! index order. Does not open any device.
//!
//! `cargo run -p voice-engine --example devices`

use libwebrtc::peer_connection_factory::{PeerConnectionFactory, native::PeerConnectionFactoryExt};

fn main() {
    let factory = PeerConnectionFactory::default();

    if !factory.acquire_platform_adm() {
        println!("no platform audio device module");
        return;
    }

    println!("recording devices:");

    for index in 0..factory.recording_devices().max(0) as u16 {
        println!(
            "  {index}: {} ({})",
            factory.recording_device_name(index),
            factory.recording_device_guid(index)
        );
    }

    println!("playout devices:");

    for index in 0..factory.playout_devices().max(0) as u16 {
        println!(
            "  {index}: {} ({})",
            factory.playout_device_name(index),
            factory.playout_device_guid(index)
        );
    }

    factory.release_platform_adm();
}
