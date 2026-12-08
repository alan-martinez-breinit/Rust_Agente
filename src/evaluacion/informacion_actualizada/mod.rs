//! Criterio 1 de la evaluación del cubo «Venta Autos»: información actualizada.
//!
//! Todo sale del backend (nunca de Artus), con las credenciales `BACKEND_*` del
//! archivo `.env`. Para cada cliente se resuelve su cuenta en el backend, se
//! leen las ejecuciones del cubo «Venta Autos» desde `hoy − 3 días` hasta
//! `hoy + 1`, se calcula el día hábil anterior y se califica el árbol completo
//! cliente → DMS → ERP → tarea → ejecuciones:
//!
//! - 10: la carga queda al día (llegó hasta el día hábil anterior o después).
//! - 5: la última ejecución terminó con error.
//! - 0: cualquier otro caso (no queda al día o no hay ejecuciones terminadas).
//!
//! La ejecución que se califica es la más reciente **terminada antes de las
//! 8:00 a.m.** del día evaluado; las que siguen en curso no cuentan. Cada tarea
//! lista todas sus ejecuciones de la ventana y marca la que se calificó.
//!
//! El módulo está partido por responsabilidad:
//!
//! - [`api_del_backend`]: llamadas HTTP y tipos de la respuesta.
//! - [`sesion_del_backend`]: inicio de sesión y catálogo de cuentas.
//! - [`resolucion_de_cuenta`]: identificador del `.env` → cuenta del backend.
//! - [`calendario`]: fechas, zona de México y día hábil anterior.
//! - [`calificacion`]: regla de 10, 5 o 0.
//! - [`resultado`]: forma del JSON y escritura en disco.
//! - [`evaluador`]: orquestación por cliente y armado del árbol.

pub(crate) mod api_del_backend;
pub(crate) mod calendario;
pub(crate) mod calificacion;
mod evaluador;
pub(crate) mod resolucion_de_cuenta;
pub(crate) mod resultado;
mod sesion_del_backend;

pub use evaluador::evaluar_cliente;
pub use sesion_del_backend::SesionDelBackend;
