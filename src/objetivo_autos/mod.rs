//! Cubo «Objetivo autos».
//!
//! Criterios de este cubo: información actualizada y formato de datos. Son copias de la
//! implementación de «Venta Autos» (`venta_autos/`), con la misma regla. La lectura de
//! `formato_datos/datos.rs` todavía toma el indicador de unidades de Venta Autos
//! (`crate::artus::INDICADOR_DE_UNIDADES`): revisarlo contra este cubo antes de usarlo.

pub mod formateo_default;
pub mod formato_datos;
pub mod homologacion;
pub mod informacion_actualizada;
pub mod informacion_duplicada;
pub mod nulos;
