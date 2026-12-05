//! Gemeinsame Gestaltung der Oberfläche: Designsystem, Komponenten und Navigation.
#![forbid(unsafe_code)]
pub mod bild;
pub mod komponenten;
pub mod navigation;
pub mod stil;
#[cfg(test)]
mod tore;
#[cfg(feature = "pruefhilfe")]
pub mod vergleich;
