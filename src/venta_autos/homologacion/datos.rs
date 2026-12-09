//! Lectura de las filas de Venta Autos para homologación y nulos: una fila por
//! combinación de las dimensiones pedidas, con `uds-vendidas` en el periodo.
//!
//! La lectura es exacta: si Artus corta la consulta en 5000 filas, se reparte por
//! servidor y por día (ver [`crate::lectura`]). Si algo no cabe, el resultado se
//! marca como incompleto.

use chrono::{Datelike, NaiveDate};
use reqwest::Client;

use crate::lectura::leer_completa;

/// Día 1 del mes de `hoy`.
pub fn primer_dia_del_mes(hoy: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(hoy.year(), hoy.month(), 1).expect("el día 1 existe en todo mes")
}

/// Filas en el mismo orden que `dimensiones` (la primera es la de servidor) y si la
/// lectura quedó completa. Un valor vacío o nulo llega como `None`.
pub async fn filas(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimensiones: &[&str],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<Vec<Option<String>>>, bool), String> {
    let lectura = leer_completa(http, direccion_api, token, clave_del_cubo, dimensiones, desde, hasta).await?;
    let filas = lectura.filas.into_iter().map(|fila| fila.valores).collect();
    Ok((filas, lectura.completa))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_primer_dia_del_mes_es_el_dia_uno() {
        let hoy = NaiveDate::from_ymd_opt(2026, 12, 9).expect("fecha válida");
        assert_eq!(primer_dia_del_mes(hoy), NaiveDate::from_ymd_opt(2026, 12, 1).expect("fecha válida"));
    }
}
