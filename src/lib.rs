//! clawdpet: a small pixel pet for the Windows desktop.
//!
//! Everything that decides what the pet does lives in plain modules with no
//! Windows code, so it is tested on any machine. Only `win` and `main.rs`
//! touch Windows.

pub mod beat;
pub mod brain;
pub mod christmas;
pub mod font;
pub mod judge;
pub mod music;
pub mod patpat;
pub mod santa;
pub mod seasonal;
pub mod seasons;
pub mod shell;
pub mod sprites;
pub mod update;

#[cfg(windows)]
pub mod win;
