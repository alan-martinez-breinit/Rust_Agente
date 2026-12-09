//! Lectura de las filas de Venta Autos para Información duplicada: una fila por
//! combinación de servidor, VIN, sucursal, compañía y tipo de venta, con las
//! unidades vendidas netas del periodo.

use chrono::NaiveDate;
use reqwest::Client;
use reqwest::header::ACCEPT;
use serde_json::{Value, json};

use crate::artus::INDICADOR_DE_UNIDADES;
use crate::calendario::formato_iso;
use crate::venta_autos::informacion_duplicada::FilaDeUnidades;

const TAMANO_DE_PAGINA: u32 = 1000;
const MAXIMO_DE_PAGINAS: u32 = 40;
/// Clave del periodo «día».
const PERIODO_DIA: u8 = 1;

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

/// Filas con sus unidades vendidas netas en [`desde`, `hasta`], paginadas.
async fn filas_del_periodo(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<Vec<FilaDeUnidades>, String> {
    let direccion = format!("{}/query.php", direccion_api.trim_end_matches('/'));
    let dims = dimensiones(dimension_de_servidor);
    let inicio = formato_iso(desde);
    let fin = formato_iso(hasta);

    let mut resultado = Vec::new();
    let mut pagina = 1u32;

    loop {
        let cuerpo = json!({
            "cubeKey": clave_del_cubo,
            "dimensions": dims,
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
            .map_err(|error| format!("error de red en la consulta de duplicados: {error}"))?;

        let estado = respuesta.status();
        if !estado.is_success() {
            let texto = respuesta.text().await.unwrap_or_default();
            return Err(format!("consulta de duplicados {estado}: {}", recortar(&texto)));
        }
        let carga: Value = respuesta
            .json()
            .await
            .map_err(|error| format!("respuesta de duplicados con formato inválido: {error}"))?;

        let columnas: Vec<&str> = carga
            .pointer("/payload/columns")
            .and_then(Value::as_array)
            .map(|cols| {
                cols.iter()
                    .filter_map(|c| c.get("slug").and_then(Value::as_str))
                    .collect()
            })
            .unwrap_or_default();
        let posicion = |nombre: &str| {
            columnas
                .iter()
                .position(|c| *c == nombre)
                .ok_or_else(|| format!("la respuesta no trae la columna «{nombre}»"))
        };
        let pos_servidor = posicion(&dims[0])?;
        let pos_vin = posicion(&dims[1])?;
        let pos_sucursal = posicion(&dims[2])?;
        let pos_companias = posicion(&dims[3])?;
        let pos_tipo = posicion(&dims[4])?;
        let pos_unidades = posicion(INDICADOR_DE_UNIDADES)?;

        if let Some(filas_de_la_pagina) = carga.pointer("/payload/rows").and_then(Value::as_array) {
            for fila in filas_de_la_pagina {
                resultado.push(FilaDeUnidades {
                    servidor: texto_de(fila.get(pos_servidor)),
                    vin: texto_de(fila.get(pos_vin)),
                    sucursal: texto_de(fila.get(pos_sucursal)),
                    companias: texto_de(fila.get(pos_companias)),
                    tipo_de_venta: texto_de(fila.get(pos_tipo)),
                    unidades: numero_de(fila.get(pos_unidades)),
                });
            }
        }

        let total_de_paginas = carga
            .pointer("/payload/infoPagination/totalPages")
            .and_then(Value::as_u64)
            .unwrap_or(1) as u32;
        if total_de_paginas > MAXIMO_DE_PAGINAS {
            return Err(format!(
                "la consulta de duplicados tiene {total_de_paginas} páginas; el tope es {MAXIMO_DE_PAGINAS}"
            ));
        }
        if pagina >= total_de_paginas {
            break;
        }
        pagina += 1;
    }

    Ok(resultado)
}

/// Filas del periodo, día por día. Artus corta cada consulta en 5000 filas; un día
/// cabe completo. Las sumas por grupo se acumulan en el criterio.
pub async fn filas(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<Vec<FilaDeUnidades>, String> {
    let mut resultado = Vec::new();
    let mut dia = desde;
    while dia <= hasta {
        resultado.extend(
            filas_del_periodo(http, direccion_api, token, clave_del_cubo, dimension_de_servidor, dia, dia).await?,
        );
        dia = dia.succ_opt().ok_or("fecha fuera de rango")?;
    }
    Ok(resultado)
}

/// Texto limpio; vacío o nulo es `None`.
fn texto_de(valor: Option<&Value>) -> Option<String> {
    match valor? {
        Value::String(texto) => {
            let limpio = texto.trim();
            if limpio.is_empty() { None } else { Some(limpio.to_string()) }
        }
        _ => None,
    }
}

/// Unidades: número o texto numérico; nulo o ilegible cuenta como 0.
fn numero_de(valor: Option<&Value>) -> f64 {
    match valor {
        Some(Value::Number(numero)) => numero.as_f64().unwrap_or(0.0),
        Some(Value::String(texto)) => texto.trim().parse().unwrap_or(0.0),
        _ => 0.0,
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
    fn las_dimensiones_empiezan_por_el_servidor() {
        let dims = dimensiones("company");
        assert_eq!(dims[0], "company");
        assert_eq!(dims[1], "vin");
        assert_eq!(dims[4], "tipo-de-venta");
    }

    #[test]
    fn las_unidades_se_leen_como_numero_o_texto() {
        assert_eq!(numero_de(Some(&Value::from(2))), 2.0);
        assert_eq!(numero_de(Some(&Value::from("1.5"))), 1.5);
        assert_eq!(numero_de(Some(&Value::Null)), 0.0);
    }

    #[test]
    fn un_texto_vacio_no_cuenta() {
        assert_eq!(texto_de(Some(&Value::from("  "))), None);
        assert_eq!(texto_de(Some(&Value::from(" V1 "))), Some("V1".to_string()));
    }
}
