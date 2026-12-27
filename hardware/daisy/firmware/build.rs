use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo must set OUT_DIR"));
    fs::write(out.join("memory.x"), linker_script()).expect("failed to install firmware memory.x");
    println!("cargo:rustc-link-search={}", out.display());
    println!("cargo:rerun-if-changed=memory-bootloader-sram.x");
}

/// The linker script for the features of this build.
fn linker_script() -> String {
    let mut script = fs::read_to_string("memory-bootloader-sram.x")
        .expect("failed to read firmware memory-bootloader-sram.x");
    // Chimera works out its rings and corners with these at each control update.
    let is_chimera = ["CARGO_FEATURE_CHIMERA", "CARGO_FEATURE_BENCH_CHIMERA"]
        .iter()
        .any(|feature| env::var_os(feature).is_some());
    if is_chimera {
        let pattern = "        *(.text.*micromath*)\n";
        assert!(
            script.contains(pattern),
            "ITCM pattern to add the functions of libm after not found"
        );
        let libm = ["4expf", "6expm1f", "5atanf", "6atan2f"]
            .map(|function| format!("        *(.text.*4libm4math{function}*)\n"))
            .concat();
        script = script.replace(pattern, &format!("{pattern}{libm}"));
    }
    // With the larger filter models, or three or four voices to a block, the
    // audio code does not fit ITCM: their control-rate updates stay in AXI SRAM with the
    // rest of the program.
    let large_code = [
        "CARGO_FEATURE_FILTER_CASCADED_SVF",
        "CARGO_FEATURE_FILTER_OTA_CASCADE",
        "CARGO_FEATURE_FILTER_STATE_VARIABLE",
        "CARGO_FEATURE_FILTER_TRANSISTOR_LADDER",
        "CARGO_FEATURE_VOICE_BLOCK_3",
        "CARGO_FEATURE_VOICE_BLOCK_4",
    ]
    .iter()
    .any(|feature| env::var_os(feature).is_some());
    if !large_code {
        return script;
    }
    let pattern = "        *(.text.control_rate.*)\n";
    assert!(
        script.contains(pattern),
        "ITCM pattern to leave out not found"
    );
    script.replace(pattern, "")
}
