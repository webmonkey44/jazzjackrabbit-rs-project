// The AngelScript compiler recurses per nested expression and statement, so long scripts need a deep stack.
// Windows gives a program's main thread 1 MB unless the executable asks for more; Linux gives 8 MB.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rustc-link-arg-bins=-Wl,--stack,16777216");
    }
}
