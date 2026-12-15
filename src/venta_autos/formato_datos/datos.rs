//! Lectura de valores para formato de datos: por cada campo del cubo, los pares
//! servidor–valor del periodo. Artus corta cada consulta en 5000 filas; los campos
//! que llegan a ese tope se devuelven como incompletos.
//!
//! Se lee un campo por consulta (servidor + campo). Se probó agrupar varios campos
//! en una consulta: los valores salen iguales, pero las combinaciones se multiplican
//! y cuesta más páginas que leerlos sueltos (33 contra 22 peticiones en 12 campos
//! de CONTINENTAL), así que no se agrupa.

use chrono::NaiveDate;
use reqwest::Client;
use reqwest::StatusCode;
use reqwest::header::ACCEPT;
use serde_json::{Value, json};

use crate::artus::INDICADOR_DE_UNIDADES;
use crate::calendario::formato_iso;
use crate::venta_autos::formato_datos::{Campo, Observacion};

const TAMANO_DE_PAGINA: u32 = 1000;
const MAXIMO_DE_PAGINAS: u32 = 5;
const PERIODO_DIA: u8 = 1;
const REINTENTOS: u32 = 5;

/// Observaciones de todos los campos dados, los campos que quedaron incompletos y
/// cuántas peticiones costó.
/// Lee campos en paralelo (concurrencia limitada) para reducir tiempo de extracción.
#[allow(dead_code)]
pub async fn observaciones(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    campos: &[Campo],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<Observacion>, Vec<String>, usize), String> {
    use std::sync::Arc;
    use tokio::task::JoinSet;

    let http = http.clone();
    let direccion_api = Arc::new(direccion_api.to_string());
    let token = Arc::new(token.to_string());
    let dimension_de_servidor = Arc::new(dimension_de_servidor.to_string());
    let max_concurrencia: usize = 3;

    let mut resultado = Vec::new();
    let mut incompletos = Vec::new();
    let mut peticiones = 0usize;
    let mut pendientes = campos.iter().cloned();
    let mut join_set: JoinSet<Result<(Campo, Vec<(String, Option<String>)>, bool, usize), String>> = JoinSet::new();

    for _ in 0..max_concurrencia {
        if let Some(campo) = pendientes.next() {
            let http = http.clone();
            let direccion_api = direccion_api.clone();
            let token = token.clone();
            let dimension_de_servidor = dimension_de_servidor.clone();
            let slug = campo.slug.clone();
            let campo2 = campo.clone();
            join_set.spawn(async move {
                let (pares, exacto, paginas) = pares_de_campo(&http, &direccion_api, &token, clave_del_cubo, &dimension_de_servidor, &slug, desde, hasta).await?;
                Ok((campo2, pares, exacto, paginas))
            });
        }
    }

    while let Some(res) = join_set.join_next().await {
        let (campo, pares, exacto, paginas) = res.map_err(|e| format!("tarea de formato falló: {e}"))??;
        peticiones += paginas;
        if !exacto {
            incompletos.push(campo.slug.clone());
        }
        for (servidor, valor) in pares {
            resultado.push(Observacion {
                servidor,
                campo: campo.clone(),
                valor,
            });
        }
        if let Some(campo) = pendientes.next() {
            let http = http.clone();
            let direccion_api = direccion_api.clone();
            let token = token.clone();
            let dimension_de_servidor = dimension_de_servidor.clone();
            let slug = campo.slug.clone();
            let campo2 = campo.clone();
            join_set.spawn(async move {
                let (pares, exacto, paginas) = pares_de_campo(&http, &direccion_api, &token, clave_del_cubo, &dimension_de_servidor, &slug, desde, hasta).await?;
                Ok((campo2, pares, exacto, paginas))
            });
        }
    }

    Ok((resultado, incompletos, peticiones))
}

#[allow(dead_code)]
async fn pares_de_campo(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    slug: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<(String, Option<String>)>, bool, usize), String> {
    // Si la base ancha de la corrida ya trae el campo, sale de ella (sin consultar Artus).
    if let Some(lectura) = crate::lectura::leer_de_la_base(clave_del_cubo, &[dimension_de_servidor, slug], crate::artus::INDICADOR_DE_UNIDADES, desde, hasta) {
        let pares = lectura
            .filas
            .into_iter()
            .map(|fila| (fila.valores[0].clone().unwrap_or_default(), fila.valores[1].clone()))
            .collect();
        return Ok((pares, lectura.completa, 0));
    }
    let direccion = format!("{}/query.php", direccion_api.trim_end_matches('/'));
    let inicio = formato_iso(desde);
    let fin = formato_iso(hasta);
    let mut resultado = Vec::new();
    let mut pagina = 1u32;
    let mut paginas = 0usize;
    let mut exacto = true;

    loop {
        let cuerpo = json!({
            "cubeKey": clave_del_cubo,
            "dimensions": [dimension_de_servidor, slug],
            "indicators": [INDICADOR_DE_UNIDADES],
            "period": { "key": PERIODO_DIA, "start": inicio, "end": fin },
            "pageSize": TAMANO_DE_PAGINA,
            "currentPage": pagina,
        });
        let carga = pedir(http, &direccion, token, &cuerpo).await?;
        paginas += 1;

        let columnas: Vec<&str> = carga
            .pointer("/payload/columns")
            .and_then(Value::as_array)
            .map(|cols| cols.iter().filter_map(|c| c.get("slug").and_then(Value::as_str)).collect())
            .unwrap_or_default();
        let pos_servidor = columnas
            .iter()
            .position(|c| *c == dimension_de_servidor)
            .ok_or_else(|| format!("la respuesta no trae la columna «{dimension_de_servidor}»"))?;
        let pos_campo = columnas
            .iter()
            .position(|c| *c == slug)
            .ok_or_else(|| format!("la respuesta no trae la columna «{slug}»"))?;

        for fila in carga.pointer("/payload/rows").and_then(Value::as_array).into_iter().flatten() {
            let servidor = match fila.get(pos_servidor) {
                Some(Value::String(texto)) => texto.trim().to_string(),
                _ => String::new(),
            };
            let valor = match fila.get(pos_campo) {
                Some(Value::String(texto)) => Some(texto.clone()),
                Some(Value::Number(numero)) => Some(numero.to_string()),
                _ => None,
            };
            resultado.push((servidor, valor));
        }

        let info = carga.pointer("/payload/infoPagination");
        let total_de_paginas = info
            .and_then(|i| i.get("totalPages"))
            .and_then(Value::as_u64)
            .unwrap_or(1) as u32;
        let es_exacto = info
            .and_then(|i| i.get("totalExact"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !es_exacto || total_de_paginas > MAXIMO_DE_PAGINAS {
            exacto = false;
        }
        if pagina >= total_de_paginas || pagina >= MAXIMO_DE_PAGINAS {
            break;
        }
        pagina += 1;
    }

    Ok((resultado, exacto, paginas))
}

/// POST con reintentos ante 429 (demasiadas peticiones).
#[allow(dead_code)]
async fn pedir(http: &Client, direccion: &str, token: &str, cuerpo: &Value) -> Result<Value, String> {
    for intento in 1..=REINTENTOS {
        crate::red::pausa().await;
        let respuesta = http
            .post(direccion)
            .bearer_auth(token)
            .header(ACCEPT, "application/json")
            .json(cuerpo)
            .send()
            .await
            .map_err(|error| format!("error de red en formato de datos: {error}"))?;

        let estado = respuesta.status();
        if estado == StatusCode::TOO_MANY_REQUESTS && intento < REINTENTOS {
            crate::red::esperar_por_429(intento).await;
            continue;
        }
        if !estado.is_success() {
            let texto = respuesta.text().await.unwrap_or_default();
            return Err(format!("consulta de formato {estado}: {}", recortar(&texto)));
        }
        return respuesta
            .json::<Value>()
            .await
            .map_err(|error| format!("respuesta de formato con formato inválido: {error}"));
    }
    Err("la consulta de formato siguió recibiendo 429 tras los reintentos".to_string())
}

#[allow(dead_code)]
fn recortar(texto: &str) -> String {
    let texto = texto.trim();
    if texto.chars().count() > 200 {
        let corto: String = texto.chars().take(200).collect();
        format!("{corto}…")
    } else {
        texto.to_string()
    }
}
