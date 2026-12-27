fn main() {
    // esp-hal's linker script, which has to come last.
    println!("cargo:rustc-link-arg=-Tlinkall.x");
}
