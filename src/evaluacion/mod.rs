//! Evaluación de los cubos de Artus por cliente.
//!
//! Cada cubo con evaluación implementada vive en su propia carpeta. Hoy solo
//! existe [`venta_autos`]; los criterios de ese cubo se cuelgan de él.

pub mod venta_autos;

pub use venta_autos::{SesionDelBackend, evaluar_cliente, preparar, registrar_error_de_artus};
