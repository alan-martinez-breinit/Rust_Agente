//! Criterio «Prefijos en dimensiones claves» del cubo «Lealtad Predictivo».
//!
//! Es la misma regla que en Venta Autos (`venta_autos::prefijos_claves`) sobre la dimensión **Clientes**: la clave de cada
//! cliente debe traer un prefijo alfanumérico antes del primer guion (en SUNROAD, después del último). Se toman los clientes
//! del mes con `cantidad-de-vins` distinto de 0 en cada servidor. La skill del cubo dice que este criterio «no aplica por
//! ahora»; se implementó por petición del usuario (2026-12-17) y el frontend todavía no lo cuenta en este cubo.
//!
//! La clave real de cada cliente se resuelve igual que en Venta Autos (catálogo `members.php`, con verificación por
//! servidor cuando un nombre tiene varias claves); por eso el módulo solo arma la vista y reutiliza el cálculo.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use reqwest::Client;

use crate::artus::{INDICADOR_DE_LEALTAD_PREDICTIVO, SLUG_DEL_CUBO_DE_LEALTAD_PREDICTIVO};
use crate::venta_autos::prefijos_claves::datos::{ClientesConClave, Vista, clientes_con_clave_de_vista};
use crate::venta_autos::prefijos_claves::{Formato, Veredicto, prefijos};

/// Dimensión cuya clave lleva el prefijo.
pub const DIMENSION: &str = "clientes";

/// Texto de la regla para el archivo de salida.
pub const REGLA_TEXTO: &str = "En la dimensión Clientes, toda clave de los clientes del mes con VINs distintos de 0 debe traer prefijo antes del primer guion (en SUNROAD, después del último), igual que en Venta Autos. Una clave sin guion no cumple. El servidor vale 10 si todas cumplen y 5 si alguna no.";

/// La vista del cubo: clientes, cantidad de VINs y sin filtros.
pub fn vista() -> Vista {
    Vista {
        slug_del_cubo: SLUG_DEL_CUBO_DE_LEALTAD_PREDICTIVO.to_string(),
        dimension: DIMENSION.to_string(),
        indicador: INDICADOR_DE_LEALTAD_PREDICTIVO.to_string(),
        filtros: Vec::new(),
        cache: "lealtad_predictivo_clientes_claves".to_string(),
        es_autos: false,
    }
}

/// Los clientes del mes de cada servidor con su clave real. `completa` dice si la lectura no se cortó.
#[allow(clippy::too_many_arguments)]
pub async fn leer(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
    identificador: &str,
    formato: Formato,
) -> Result<ClientesConClave, String> {
    clientes_con_clave_de_vista(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        desde,
        hasta,
        identificador,
        formato,
        &vista(),
    )
    .await
}

/// Calificación por servidor con la regla de Venta Autos (10 o 5, todo o nada), DMS y cubo.
pub fn prefijos_de_lealtad(datos: &ClientesConClave, formato: Formato, dms_de: &BTreeMap<String, String>) -> Veredicto {
    prefijos(&datos.filas, formato, dms_de)
}
