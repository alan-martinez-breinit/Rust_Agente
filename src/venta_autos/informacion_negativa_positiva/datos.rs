//! Lectura de las filas de Venta Autos para Información negativa o positiva: una
//! fila por combinación de servidor, compañía y tipo de movimiento, con las
//! unidades vendidas netas del periodo.
//!
//! La lectura es exacta: si Artus corta la consulta en 5000 filas, se reparte por
//! servidor y por día (ver [`crate::lectura`]). Si algo no cabe, el resultado se
//! marca como incompleto.

use chrono::NaiveDate;
use reqwest::Client;

use crate::lectura::leer_completa;
use crate::venta_autos::informacion_negativa_positiva::FilaDeMovimiento;

/// Dimensiones que se piden: servidor, compañía y tipo de movimiento.
pub fn dimensiones(dimension_de_servidor: &str) -> [String; 3] {
    [
        dimension_de_servidor.to_string(),
        "companias".to_string(),
        "tipo-movimiento".to_string(),
    ]
}

/// Filas con sus unidades netas en [`desde`, `hasta`] y si la lectura quedó completa.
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
    let lectura = leer_completa(http, direccion_api, token, clave_del_cubo, &referencias, desde, hasta).await?;

    let filas = lectura
        .filas
        .into_iter()
        .map(|fila| FilaDeMovimiento {
            servidor: fila.valores[0].clone(),
            compania: fila.valores[1].clone(),
            tipo_de_movimiento: fila.valores[2].clone(),
            unidades: fila.unidades,
        })
        .collect();
    Ok((filas, lectura.completa))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn las_dimensiones_son_servidor_compania_y_movimiento() {
        let dims = dimensiones("servidor");
        assert_eq!(dims[0], "servidor");
        assert_eq!(dims[1], "companias");
        assert_eq!(dims[2], "tipo-movimiento");
    }
}
