//! Criterio de formato de datos del cubo «Inventario Autos».
//!
//! Es la misma regla que en Venta Autos (ver [`crate::venta_autos::formato_datos`]): solo se revisan los campos cuyo
//! nombre contiene «FECHA», y cada servidor vale 10 si todos cumplen y 5 si alguno no. Lo único que cambia es el
//! indicador con el que se leen los valores: el de existencia (`uds-existencia`), en [`datos`].

pub mod datos;

pub use crate::venta_autos::formato_datos::{Campo, Observacion, Veredicto, es_campo_de_fecha, formato_de_datos};
