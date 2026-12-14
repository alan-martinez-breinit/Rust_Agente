//! Cubo «Venta Servicio y Refacciones» (`VentaServicioYRefacciones`, slug `venta-servicio-y-refacciones`).
//!
//! Criterios de este cubo: información actualizada y formato de datos. La información actualizada se mide
//! sobre el indicador de Venta ($) (`venta`), no con unidades.
//! Su lectura en Artus debe pedir ese indicador, no las unidades de Venta Autos.

pub mod formato_datos;
pub mod informacion_actualizada;
