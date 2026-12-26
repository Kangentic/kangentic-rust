//! Lets the helper find Chromium's library in its own folder on Linux.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let is = |name: &str, value: &str| std::env::var(name).is_ok_and(|is| is == value);
    if is("CARGO_CFG_TARGET_OS", "linux") && is("CARGO_FEATURE_ENGINE", "1") {
        println!("cargo::rustc-link-arg-bin=kangentic-chromium=-Wl,-rpath,$ORIGIN");
    }
}
