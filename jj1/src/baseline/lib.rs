//! The emulator: a 386 core, Borland RTM / DPMI / DOS high-level emulation,
//! VGA, PIT/PIC/keyboard, Sound Blaster and GUS, running the original
//! JAZZ.EXE. It is the reference the Rust game is verified against. Routine
//! replacements plug in through `Machine`'s extension points (trap handler,
//! port state, frame extensions); nothing here depends on the game port.
pub use shared::{config, drivers, swdata, filter, font, logic, png, setup, term, vga, wide};

pub mod alloc;
pub mod app;
pub mod cpu;
pub mod debug;
pub mod dlog;
pub mod frontend;
pub mod frontend_term;
pub mod gus;
pub mod hle;
pub mod lockstep;
pub mod machine;
pub mod ne;
pub mod pc;
pub mod relayout;
pub mod sb;
pub mod smooth;
