//! SharkViewer: shows a capture device or camera on screen with as little
//! delay as possible, and remembers how. This crate holds everything that does
//! not draw: devices, modes, pictures, sound and settings. The window lives in
//! the executable.

pub mod audio;
pub mod capture;
pub mod frame;
pub mod i18n;
pub mod record;
pub mod settings;
pub mod video;
