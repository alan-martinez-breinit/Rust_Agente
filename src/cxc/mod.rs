//! Cubo «CxC» (slug `cxc`, indicador `saldo`).
//!
//! Criterios conectados (ver `evaluar_cxc` en `main.rs`): `informacion_actualizada` (Fecha al día hábil anterior, por
//! servidor), `homologacion` (Compañía y Sucursal llenas; Área de Negocio con los 5 valores permitidos), `nulos`,
//! `formateo_default` (Fecha Venc = 1900-01-01 cuando no hay fecha; Folio, Cliente y Fecha llenos) y `prefijos_claves`
//! (Clientes, como Venta Autos). No lleva Información duplicada ni Negativa o positiva.
//!
//! Los criterios comparten los tipos de salida de los otros cubos (`informacion_fin_op`, `objetivo_autos::homologacion`).

pub mod formateo_default;
pub mod homologacion;
pub mod informacion_actualizada;
pub mod nulos;
pub mod prefijos_claves;

/// Dimensiones de tiempo del cubo: no son de texto y no se revisan en Nulls ni en Formateo de datos.
pub const DIMENSIONES_DE_TIEMPO: [&str; 12] = [
    "dia",
    "mes",
    "ano",
    "nombre-mes",
    "nombre-largo-mes",
    "semana",
    "trimestre",
    "calendario-4-4-5",
    "calendario-5-4-4",
    "solo-semana",
    "solo-trimestre",
    "solo-mes",
];
