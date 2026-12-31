//! Cubo «Venta vs inventario»: en Artus es «Ventas vs Días Inv Mayor» (slug `ventas-vs-dias-inv-mayor`). Cada fila es una venta
//! con el inventario del que salió (VIN, sucursal y fecha de alta del inventario, días en inventario y diferencia de días).
//!
//! Criterios (los dio el usuario; todos por servidor, con las reglas de los demás cubos):
//! - **Información actualizada:** con FechaFinOP, igual que Objetivos Autos (`informacion_fin_op`, en `main.rs`).
//! - **Homologación** (`homologacion`): Compañía y Sucursal llenas con sus subatributos.
//! - **Nulls, NA o vacíos** (`nulos`): todas las dimensiones de texto sin NULL, *NA ni vacíos.
//! - **Formato de datos** (`formateo_default`): lo mismo que los demás cubos (vacío = NA; Compañía y Sucursal homologadas).
//!
//! Las filas existen cuando `unidades-en-inventario-disp` es distinto de 0 (una por VIN vendido; en el probado, todas lo son).

pub mod formateo_default;
pub mod homologacion;
pub mod nulos;

/// Dimensiones de tiempo del cubo: no se revisan en Nulls ni en Formato de datos.
pub const DIMENSIONES_DE_TIEMPO: [&str; 3] = ["dia", "mes", "ano"];
