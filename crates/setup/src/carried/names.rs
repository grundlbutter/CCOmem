//! The names of the program files that the setup program carries. The build script takes
//! this file in as well, so the names are written once.

/// The three programs of CCOmem, in the order in which they are carried and written: the
/// reader, the app, and the app without a console window.
pub const NAMES: [&str; 3] = ["ccomem-reader.exe", "ccomem.exe", "ccomemw.exe"];
