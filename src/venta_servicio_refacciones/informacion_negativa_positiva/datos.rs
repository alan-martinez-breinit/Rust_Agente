//! Lectura de Venta Servicio y Refacciones para Información negativa o positiva: una fila por servidor, compañía y tipo de
//! movimiento, con la venta ($) del periodo. El tipo de movimiento viene como «Cancelacion» o «Facturacion»; aquí se pasa a
//! mayúsculas para que se compare igual que en Venta Autos («CANCELACION»).
//!
//! La lectura es exacta: si Artus corta la consulta en 5000 filas, se reparte por servidor y por día (ver
//! [`crate::lectura`]). Si algo no cabe, el resultado se marca como incompleto.

use chrono::NaiveDate;
use reqwest::Client;

use crate::artus::INDICADOR_DE_VENTA;
use crate::venta_autos::informacion_negativa_positiva::FilaDeMovimiento;

/// Dimensiones que se piden, en este orden: servidor, compañía y tipo de movimiento del cubo de Servicio.
pub fn dimensiones(dimension_de_servidor: &str) -> [String; 3] {
    [
        dimension_de_servidor.to_string(),
        "companias".to_string(),
        "tipo-de-movimiento".to_string(),
    ]
}

/// Filas con su venta en [`desde`, `hasta`] y si la lectura quedó completa.
pub async fn filas(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<FilaDeMovimiento>, bool), String> {
    let dims = dimensiones(dimension_de_servidor);
    let referencias: Vec<&str> = dims.iter().map(String::as_str).collect();
    let lectura = crate::lectura::leer_completa_con_indicador(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        INDICADOR_DE_VENTA,
        &referencias,
        desde,
        hasta,
    )
    .await?;
    let completa = lectura.completa;
    let filas = lectura
        .filas
        .into_iter()
        .map(|fila| FilaDeMovimiento {
            servidor: fila.valores[0].clone(),
            compania: fila.valores[1].clone(),
            tipo_de_movimiento: fila.valores[2].clone().map(|tipo| tipo.trim().to_uppercase()),
            unidades: fila.unidades,
        })
        .collect();
    Ok((filas, completa))
}
