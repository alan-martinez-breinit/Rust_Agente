//! Cubo «Inventario Autos».
//!
//! Criterio 1: información actualizada (por servidor, Company), con existencia distinta de 0 y dos
//! rutas según el cubo: con **FechaFinOP** (`fec-finop`) se mira si el servidor tiene la fecha de hoy
//! o la del día hábil anterior (y si corre antes de medianoche, según «Cargas de noche» del
//! backend); sin ella se usa la **Fecha Entrada Inventario** (`fecha-entrada-inventario`) máxima del
//! servidor, con escalones de 10 a 5. Ver `informacion_actualizada`.
//!
//! Criterio de nulos, NA o vacíos: compañía, sucursal, tipo de vehículo, versión, nuevo/usado y marca de sucursal sin NULL, *NA ni vacíos (ver `nulos`).
//!
//! Criterio de información duplicada: un VIN no puede sumar más de 1 unidad de existencia (ver `informacion_duplicada`).
//!
//! Criterio de homologación: compañía, sucursal y marca de sucursal llenas; tipo de vehículo y versión sin NA (ver `homologacion`).
//!
//! Criterio 2: formato de datos, la misma regla que en Venta Autos sobre los campos de fecha del cubo, leídos
//! con el indicador de existencia (ver `formato_datos`).

pub mod formato_datos;
pub mod homologacion;
pub mod informacion_duplicada;
pub mod nulos;
pub mod informacion_actualizada;
