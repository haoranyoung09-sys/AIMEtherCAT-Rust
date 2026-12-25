use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let h750 = env::var_os("CARGO_FEATURE_H750").is_some();
    let h723 = env::var_os("CARGO_FEATURE_H723").is_some();

    let memory_file = match (h750, h723) {
        (true, false) => "memory-h750.x",
        (false, true) => "memory-h723.x",
        (true, true) => {
            panic!(
                "Features `h750` and `h723` are mutually exclusive; pass `--no-default-features --features h723` for STM32H723."
            );
        }
        (false, false) => {
            panic!(
                "Enable exactly one MCU feature: `--features h750` or `--no-default-features --features h723`."
            );
        }
    };

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR not set"));
    fs::copy(memory_file, out_dir.join("memory.x"))
        .expect("failed to copy selected STM32H7 memory.x into OUT_DIR");

    println!("cargo:rustc-link-search={}", out_dir.display());
    println!("cargo:rerun-if-changed=memory-h750.x");
    println!("cargo:rerun-if-changed=memory-h723.x");
    println!("cargo:rerun-if-changed=build.rs");
}
