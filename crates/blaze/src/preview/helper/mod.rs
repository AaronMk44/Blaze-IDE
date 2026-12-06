//! The preview helper: the code that runs only in the `blaze --preview-helper` process.
//! Everything that decodes a file from outside Blaze lives here.

pub mod office;
pub mod pdf;
pub mod raster;
pub mod svg;
