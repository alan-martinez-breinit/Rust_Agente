//! Cubo «Inventario Autos».
//!
//! Criterio 1: información actualizada (por servidor, Company), con existencia distinta de 0 y dos
//! rutas según el cubo: con **FechaFinOP** (`fec-finop`) se mira si el servidor tiene la fecha de hoy
//! o la del día hábil anterior (y si corre antes de medianoche, según «Cargas de noche» del
//! backend); sin ella se usa la **Fecha Entrada Inventario** (`fecha-entrada-inventario`) máxima del
//! servidor, con escalones de 10 a 5. Ver `informacion_actualizada`.
//!
//! Criterio 2: formato de datos, copia del de «Venta Autos». La lectura de
//! `formato_datos/datos.rs` todavía toma el indicador de unidades de Venta Autos
//! (`crate::artus::INDICADOR_DE_UNIDADES`): revisarlo contra este cubo antes de conectarlo.

pub mod formato_datos;
pub mod informacion_actualizada;
