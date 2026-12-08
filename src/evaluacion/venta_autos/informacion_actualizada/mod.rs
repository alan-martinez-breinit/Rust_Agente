//! Criterio 1 de la evaluación del cubo «Venta Autos»: información actualizada.
//!
//! La frescura se mide con la API de Artus del propio cliente (`date_key` /
//! dimensión `dia` sobre `uds-vendidas`, regla todo o nada por servidor). La
//! estructura del resultado (DMS → servidor/ERP → tarea → ejecuciones) se arma
//! con el backend DCA, que es la fuente de los DMS y de las ejecuciones.
//!
//! - 10: todos los servidores llegan al día hábil anterior.
//! - 0: un solo servidor atrasado invalida todo el criterio.
//!
//! Día hábil anterior: ayer, saltando el domingo (las cargas corren de lunes a
//! sábado). El `date_key` es el valor de la dimensión `dia` del cubo.
//!
//! El módulo está partido por responsabilidad:
//!
//! - [`api_de_artus`]: llamadas HTTP a Artus, esquema y consulta paginada.
//! - [`api_del_backend`]: llamadas HTTP al backend DCA (monitor/ejecuciones).
//! - [`sesion_del_backend`]: sesión y catálogo de cuentas del backend.
//! - [`resolucion_de_cuenta`]: empareja el identificador del `.env` con la cuenta.
//! - [`calendario`]: fechas, zona de México y día hábil anterior.
//! - [`calificacion`]: regla de 10 o 0 por servidor y para el cubo.
//! - [`resultado`]: forma del JSON y escritura en disco.
//! - [`evaluador`]: orquestación por cliente.

pub(crate) mod api_de_artus;
pub(crate) mod api_del_backend;
pub(crate) mod calendario;
pub(crate) mod calificacion;
mod evaluador;
pub(crate) mod resolucion_de_cuenta;
pub(crate) mod resultado;
pub(crate) mod sesion_del_backend;

pub use evaluador::evaluar_cliente;
pub use evaluador::registrar_error_de_artus;
pub use sesion_del_backend::SesionDelBackend;
