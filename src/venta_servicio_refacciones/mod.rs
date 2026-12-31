//! Cubo «Venta Servicio y Refacciones» (`VentaServicioYRefacciones`, slug `venta-servicio-y-refacciones`).
//!
//! Criterios de este cubo: información actualizada y formato de datos. La información actualizada se mide
//! sobre el indicador de Venta ($) (`venta`), no con unidades.
//! Su lectura en Artus debe pedir ese indicador, no las unidades de Venta Autos.

pub mod formato_datos;
pub mod homologacion;
pub mod informacion_duplicada;
pub mod nulls_na_vacios;
pub mod prefijos_claves;
pub mod informacion_actualizada;
pub mod informacion_negativa_positiva;

/// Dimensiones de la base temporal de Venta Servicio y Refacciones: las que usan homologación y nulos. Sin fechas
/// (formato las lee campo por campo), sin folios (duplicados) y sin clientes ni refacciones (prefijos y el Cliente de
/// nulos se leen aparte, porque su combinación con el resto multiplicaría las filas).
pub const DIMENSIONES_DE_LA_BASE: [&str; 7] = [
    "companias",
    "sucursal",
    "marca-sucursal",
    "clase-tipo-orden",
    "sub-tipo-venta",
    "tipo-venta-serv-most",
    "tipo-de-vehiculo",
];
