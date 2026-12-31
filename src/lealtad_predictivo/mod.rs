//! Cubo «Lealtad Predictivo» (slug `lealtad-predictivo`).
//!
//! Criterios conectados (ver `evaluar_lealtad_predictivo` en `main.rs`): homologación (el examen de Compañía y Sucursal de
//! `objetivo_servicios::homologacion`), `nulos`, `consideraciones_del_modelo` (los 4 tipos de razón de próximo servicio) y
//! `prefijos_claves` (Clientes, como Venta Autos).
//!
//! `formato_datos` e `informacion_actualizada` son copias viejas de la implementación de «Venta Autos» (`venta_autos/`) que
//! no están conectadas; la lectura de `formato_datos/datos.rs` todavía toma el indicador de unidades de Venta Autos
//! (`crate::artus::INDICADOR_DE_UNIDADES`): revisarlo contra este cubo antes de usarlo.

pub mod consideraciones_del_modelo;
pub mod formato_datos;
pub mod informacion_actualizada;
pub mod nulos;
pub mod prefijos_claves;
