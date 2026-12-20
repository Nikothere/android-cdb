//! The desktop build.
//!
//! Android enters the app at `android_main` in the library instead (see
//! `src/lib.rs`); this binary exists so the same code can still be built,
//! run and tested on a PC, which is the quickest way to see a change to the
//! chat without waiting for an emulator.

fn main() -> Result<(), slint::PlatformError> {
    p2p_chat::run()
}
