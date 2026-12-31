//! Cubo «Objetivos Servicio» (slug `objetivos-servicio`).
//!
//! Se evalúa con las mismas reglas que Objetivos Autos (`objetivo_autos::reglas`); `informacion_duplicada` es «No aplica».
//! `homologacion` es el examen por DMS que usan otros cubos. `informacion_actualizada` es una copia vieja de la regla de
//! «Venta Autos» que no está conectada.

pub mod homologacion;
pub mod informacion_actualizada;
pub mod informacion_duplicada;
