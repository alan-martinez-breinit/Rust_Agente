//! Cubo «Objetivos Autos».
//!
//! Sus reglas, que Objetivos Servicio comparte, están en [`reglas`]; `informacion_duplicada` es «No aplica». `homologacion`
//! trae los tipos del examen por DMS que usan otros cubos. `informacion_actualizada` es una copia vieja de la regla de
//! «Venta Autos» que no está conectada.

pub mod homologacion;
pub mod informacion_actualizada;
pub mod informacion_duplicada;
pub mod reglas;
