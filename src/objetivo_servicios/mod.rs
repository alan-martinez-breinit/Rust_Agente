//! Cubo «Objetivos Servicio» (slug `objetivos-servicio`).
//!
//! Criterios conectados (ver `evaluar_objetivo_servicio` en `main.rs`): `homologacion`, `informacion_duplicada` (No
//! aplica), `nulos` y `formateo_default`. Comparten tipos y calificación con Objetivos Autos (`objetivo_autos/`).
//!
//! `formato_datos` e `informacion_actualizada` son copias viejas de la implementación de «Venta Autos» (`venta_autos/`)
//! que no están conectadas; la lectura de `formato_datos/datos.rs` todavía toma el indicador de unidades de Venta Autos
//! (`crate::artus::INDICADOR_DE_UNIDADES`): revisarlo contra este cubo antes de usarlo.

pub mod formateo_default;
pub mod formato_datos;
pub mod homologacion;
pub mod informacion_actualizada;
pub mod informacion_duplicada;
pub mod nulos;
