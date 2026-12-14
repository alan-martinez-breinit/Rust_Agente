//! Cubo «CxC».
//!
//! Criterios de este cubo: información actualizada y formato de datos. Son copias de la
//! implementación de «Venta Autos» (`venta_autos/`), con la misma regla. La lectura de
//! `formato_datos/datos.rs` todavía toma el indicador de unidades de Venta Autos
//! (`crate::artus::INDICADOR_DE_UNIDADES`): en CxC ese indicador probablemente no existe,
//! así que hay que cambiarlo por el del cubo antes de usarlo.

pub mod formato_datos;
pub mod informacion_actualizada;
