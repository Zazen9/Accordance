use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=../rnnoise-worklet");
    println!("cargo:rerun-if-changed=../speech-gate");
    println!("cargo:rerun-if-changed=../../Cargo.lock");
    if env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("wasm32") {
        return;
    }

    // The worklet has its own freestanding Wasm instance and no wasm-bindgen
    // imports. Give the nested build a separate target directory to avoid
    // locking the outer Cargo invocation's target directory.
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let status = Command::new(env::var_os("CARGO").unwrap())
        .args([
            "build",
            "--locked",
            "--release",
            "--target",
            "wasm32-unknown-unknown",
            "-p",
            "rnnoise-worklet",
            "--target-dir",
        ])
        .arg(&out)
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .status()
        .expect("could not launch the RNNoise worklet build");
    assert!(status.success(), "could not build the RNNoise worklet");
}
