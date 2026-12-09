//! Lectura de las filas de Venta Autos para Información duplicada: una fila por
//! combinación de servidor, VIN, sucursal, compañía y tipo de venta, con las
//! unidades vendidas netas del periodo.
//!
//! La lectura es exacta: si Artus corta la consulta en 5000 filas, se reparte por
//! servidor y por día (ver [`crate::lectura`]). Si algo no cabe, el resultado se
//! marca como incompleto.

use chrono::NaiveDate;
use reqwest::Client;

use crate::lectura::leer_completa;
use crate::venta_autos::informacion_duplicada::FilaDeUnidades;

/// Dimensiones que se piden, en este orden: servidor, VIN, sucursal, compañía y tipo de venta.
pub fn dimensiones(dimension_de_servidor: &str) -> [String; 5] {
    [
        dimension_de_servidor.to_string(),
        "vin".to_string(),
        "sucursal".to_string(),
        "companias".to_string(),
        "tipo-de-venta".to_string(),
    ]
}

/// Filas con sus unidades vendidas netas en [`desde`, `hasta`] y si la lectura
/// quedó completa.
pub async fn filas(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<FilaDeUnidades>, bool), String> {
    let dims = dimensiones(dimension_de_servidor);
    let referencias: Vec<&str> = dims.iter().map(String::as_str).collect();
    let lectura = leer_completa(http, direccion_api, token, clave_del_cubo, &referencias, desde, hasta).await?;

    let filas = lectura
        .filas
        .into_iter()
        .map(|fila| FilaDeUnidades {
            servidor: fila.valores[0].clone(),
            vin: fila.valores[1].clone(),
            sucursal: fila.valores[2].clone(),
            companias: fila.valores[3].clone(),
            tipo_de_venta: fila.valores[4].clone(),
            unidades: fila.unidades,
        })
        .collect();
    Ok((filas, lectura.completa))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn las_dimensiones_empiezan_por_el_servidor() {
        let dims = dimensiones("company");
        assert_eq!(dims[0], "company");
        assert_eq!(dims[1], "vin");
        assert_eq!(dims[4], "tipo-de-venta");
    }
}
