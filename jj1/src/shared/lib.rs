//! Code used by both the emulator (baseline) and the Rust game (final):
//! the VGA display model, fonts, PNG output, configuration, the setup
//! utility and its terminal front end, the widescreen view, logic hashing.
pub mod config;
pub mod filter;
pub mod font;
pub mod logic;
pub mod png;
pub mod setup;
pub mod term;
pub mod vga;
pub mod wide;
