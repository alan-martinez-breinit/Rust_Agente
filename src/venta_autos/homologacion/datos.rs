//! Lectura de las filas de Venta Autos para Homologación: una fila por combinación
//! de las dimensiones pedidas, con `uds-vendidas` en el periodo.

use chrono::{Datelike, NaiveDate};
use reqwest::Client;
use reqwest::header::ACCEPT;
use serde_json::{Value, json};

use crate::artus::INDICADOR_DE_UNIDADES;
use crate::calendario::formato_iso;

const TAMANO_DE_PAGINA: u32 = 1000;
const MAXIMO_DE_PAGINAS: u32 = 40;
/// Clave del periodo «día».
const PERIODO_DIA: u8 = 1;

/// Día 1 del mes de `hoy`.
pub fn primer_dia_del_mes(hoy: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(hoy.year(), hoy.month(), 1).expect("el día 1 existe en todo mes")
}

/// Filas de la consulta, en el mismo orden que `dimensiones`. Un valor vacío o
/// nulo llega como `None`; cualquier otro valor llega como texto.
async fn filas_del_periodo(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimensiones: &[&str],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<Vec<Vec<Option<String>>>, String> {
    let direccion = format!("{}/query.php", direccion_api.trim_end_matches('/'));
    let inicio = formato_iso(desde);
    let fin = formato_iso(hasta);

    let mut resultado = Vec::new();
    let mut pagina = 1u32;

    loop {
        let cuerpo = json!({
            "cubeKey": clave_del_cubo,
            "dimensions": dimensiones,
            "indicators": [INDICADOR_DE_UNIDADES],
            "period": { "key": PERIODO_DIA, "start": inicio, "end": fin },
            "pageSize": TAMANO_DE_PAGINA,
            "currentPage": pagina,
        });

        let respuesta = http
            .post(&direccion)
            .bearer_auth(token)
            .header(ACCEPT, "application/json")
            .json(&cuerpo)
            .send()
            .await
            .map_err(|error| format!("error de red en la consulta de homologación: {error}"))?;

        let estado = respuesta.status();
        if !estado.is_success() {
            let texto = respuesta.text().await.unwrap_or_default();
            return Err(format!("consulta de homologación {estado}: {}", recortar(&texto)));
        }
        let carga: Value = respuesta
            .json()
            .await
            .map_err(|error| format!("respuesta de homologación con formato inválido: {error}"))?;

        let columnas: Vec<&str> = carga
            .pointer("/payload/columns")
            .and_then(Value::as_array)
            .map(|cols| {
                cols.iter()
                    .filter_map(|c| c.get("slug").and_then(Value::as_str))
                    .collect()
            })
            .unwrap_or_default();
        let posiciones: Vec<usize> = dimensiones
            .iter()
            .map(|dimension| {
                columnas
                    .iter()
                    .position(|c| c == dimension)
                    .ok_or_else(|| format!("la respuesta no trae la columna «{dimension}»"))
            })
            .collect::<Result<_, _>>()?;

        if let Some(filas_de_la_pagina) = carga.pointer("/payload/rows").and_then(Value::as_array) {
            for fila in filas_de_la_pagina {
                resultado.push(
                    posiciones
                        .iter()
                        .map(|posicion| valor_de(fila.get(*posicion)))
                        .collect(),
                );
            }
        }

        let total_de_paginas = carga
            .pointer("/payload/infoPagination/totalPages")
            .and_then(Value::as_u64)
            .unwrap_or(1) as u32;
        if total_de_paginas > MAXIMO_DE_PAGINAS {
            return Err(format!(
                "la consulta de homologación tiene {total_de_paginas} páginas; el tope es {MAXIMO_DE_PAGINAS}"
            ));
        }
        if pagina >= total_de_paginas {
            break;
        }
        pagina += 1;
    }

    Ok(resultado)
}

/// Filas del periodo, día por día. Artus corta cada consulta en 5000 filas, así que
/// un mes entero puede llegar incompleto; un día cabe completo.
pub async fn filas(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimensiones: &[&str],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<Vec<Vec<Option<String>>>, String> {
    let mut resultado = Vec::new();
    let mut dia = desde;
    while dia <= hasta {
        resultado.extend(
            filas_del_periodo(http, direccion_api, token, clave_del_cubo, dimensiones, dia, dia).await?,
        );
        dia = dia.succ_opt().ok_or("fecha fuera de rango")?;
    }
    Ok(resultado)
}

fn valor_de(valor: Option<&Value>) -> Option<String> {
    match valor? {
        Value::Null => None,
        Value::String(texto) => {
            let limpio = texto.trim();
            if limpio.is_empty() { None } else { Some(limpio.to_string()) }
        }
        otro => Some(otro.to_string()),
    }
}

fn recortar(texto: &str) -> String {
    let texto = texto.trim();
    if texto.chars().count() > 200 {
        let corto: String = texto.chars().take(200).collect();
        format!("{corto}…")
    } else {
        texto.to_string()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_primer_dia_del_mes_es_el_dia_uno() {
        let hoy = NaiveDate::from_ymd_opt(2026, 12, 9).expect("fecha válida");
        assert_eq!(primer_dia_del_mes(hoy), NaiveDate::from_ymd_opt(2026, 12, 1).expect("fecha válida"));
    }

    #[test]
    fn un_valor_nulo_o_vacio_no_cuenta_como_texto() {
        assert_eq!(valor_de(Some(&Value::Null)), None);
        assert_eq!(valor_de(Some(&Value::from("   "))), None);
        assert_eq!(valor_de(Some(&Value::from(" BMW "))), Some("BMW".to_string()));
        assert_eq!(valor_de(None), None);
    }
}
