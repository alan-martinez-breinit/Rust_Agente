//! Lectura de las filas de Venta Autos para homologación y nulos: una fila por
//! combinación de las dimensiones pedidas, con `uds-vendidas` en el periodo.
//!
//! Solo se evalúan las filas con unidades vendidas distintas de 0 (positivas o negativas), igual que en
//! prefijos: una fila en 0 no cuenta. No se suma ni se resta nada.
//!
//! La lectura es exacta: si Artus corta la consulta en 5000 filas, se reparte por
//! servidor y por día (ver [`crate::lectura`]). Si algo no cabe, el resultado se
//! marca como incompleto.

use chrono::{Datelike, NaiveDate};
use reqwest::Client;

use crate::lectura::{Fila, leer_completa};

/// Día 1 del mes de `hoy`.
pub fn primer_dia_del_mes(hoy: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(hoy.year(), hoy.month(), 1).expect("el día 1 existe en todo mes")
}

/// Filas con unidades distintas de 0, en el mismo orden que `dimensiones` (la primera es la de servidor), y si la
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
    Ok((valores_de_filas_con_unidades(lectura.filas), lectura.completa))
}

/// Los valores de las filas que tienen unidades distintas de 0. Una fila en 0 no se evalúa.
/// Al final de cada fila va su cantidad de unidades (como texto) para poder decir dónde salió un problema.
fn valores_de_filas_con_unidades(filas: Vec<Fila>) -> Vec<Vec<Option<String>>> {
    filas
        .into_iter()
        .filter(|fila| fila.unidades.abs() > 1e-9)
        .map(|fila| {
            let mut valores = fila.valores;
            valores.push(Some(fila.unidades.to_string()));
            valores
        })
        .collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn fila(valor: &str, unidades: f64) -> Fila {
        Fila {
            valores: vec![Some(valor.to_string())],
            unidades,
            mas: Vec::new(),
        }
    }

    #[test]
    fn solo_se_evaluan_las_filas_con_unidades_distintas_de_cero() {
        let filas = vec![fila("A", 2.0), fila("B", 0.0), fila("C", -1.0)];

        let valores = valores_de_filas_con_unidades(filas);

        // 2 y −1 cuentan (positivas y negativas); la fila en 0 no. Cada fila trae sus unidades al final.
        assert_eq!(
            valores,
            vec![
                vec![Some("A".to_string()), Some("2".to_string())],
                vec![Some("C".to_string()), Some("-1".to_string())]
            ]
        );
    }

    #[test]
    fn no_se_suma_ni_se_resta_una_fila_en_cero_no_se_compensa_con_otra() {
        // Dos filas del mismo valor, +1 y −1: las dos tienen unidades distintas de 0 y las dos se evalúan.
        let filas = vec![fila("NA", 1.0), fila("NA", -1.0)];

        assert_eq!(valores_de_filas_con_unidades(filas).len(), 2);
    }

    #[test]
    fn el_primer_dia_del_mes_es_el_dia_uno() {
        let hoy = NaiveDate::from_ymd_opt(2026, 12, 9).expect("fecha válida");
        assert_eq!(primer_dia_del_mes(hoy), NaiveDate::from_ymd_opt(2026, 12, 1).expect("fecha válida"));
    }
}
