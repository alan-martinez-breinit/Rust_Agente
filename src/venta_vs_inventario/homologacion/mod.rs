//! Homologación de «Venta vs inventario»: Compañía y Sucursal llenas con sus subatributos. Es el examen de 10 puntos por DMS de
//! Objetivos Servicio, Lealtad y Finanzas (`objetivo_servicios::homologacion`); aquí solo cambia el indicador de existencia.

use chrono::NaiveDate;
use reqwest::Client;

use crate::artus::INDICADOR_DE_VENTA_VS_INVENTARIO;
pub use crate::objetivo_servicios::homologacion::{Fila, Presentes, REGLA_TEXTO, homologacion_de};

/// Filas del cubo con servidor, Compañía y Sucursal (una por VIN con unidades en inventario distintas de 0). Devuelve también si
/// la lectura quedó completa.
pub async fn filas(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    presentes: Presentes,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<Fila>, bool), String> {
    crate::objetivo_servicios::homologacion::filas_con_indicador(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        INDICADOR_DE_VENTA_VS_INVENTARIO,
        dimension_de_servidor,
        presentes,
        desde,
        hasta,
    )
    .await
}
