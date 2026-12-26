//! The audium command. Everything it does is in the library beside it.

#[cfg(target_family = "wasm")]
compile_error!("there is no audium command for the web, only the library: build with --lib");

#[cfg(not(target_family = "wasm"))]
fn main() -> anyhow::Result<()> {
    audium::run()
}
