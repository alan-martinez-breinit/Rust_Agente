//! Lectura para el criterio de prefijos: los clientes del mes de cada servidor con su clave real.
//!
//! `query.php` devuelve el nombre del cliente, no su clave. La clave se busca en el catálogo de Clientes
//! (`members.php`, que trae clave y descripción) y, cuando un mismo nombre tiene una clave sin prefijo y otra con
//! prefijo, un filtro por clave en `query.php` dice en qué servidores vendió la clave sin prefijo. Lo que se pide
//! al catálogo se guarda 24 horas en `cache/`, porque casi no cambia.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use chrono::NaiveDate;
use reqwest::header::ACCEPT;
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};

use crate::artus::SLUG_DEL_CUBO;
use crate::lectura::{leer_completa, leer_filtrada};
use crate::venta_autos::prefijos_claves::claves::{
    ClienteDelMes, asignar_claves, claves_con_la_descripcion, claves_por_verificar, clientes_del_mes, normalizar,
    unidades_distintas_de_cero, CLAVE_SIN_CLIENTE,
};
use crate::venta_autos::prefijos_claves::{FilaDeCliente, Formato};

/// Dimensión de clientes del cubo.
const DIMENSION_DE_CLIENTES: &str = "clientes";
/// Miembros por página del catálogo.
const TAMANO_DE_PAGINA: u32 = 500;
/// Páginas que se recorren buscando un nombre: Artus corta el catálogo en 5000 miembros.
const MAXIMO_DE_PAGINAS: u32 = 10;
const REINTENTOS: u32 = 5;
/// Cuánto vale lo guardado del catálogo.
const VIGENCIA_DEL_CATALOGO: Duration = Duration::from_secs(24 * 3600);

/// Dimensiones que se piden, en este orden: servidor y clientes.
pub fn dimensiones(dimension_de_servidor: &str) -> [String; 2] {
    [dimension_de_servidor.to_string(), DIMENSION_DE_CLIENTES.to_string()]
}

/// Los clientes del mes con su clave, lo que no se pudo ubicar en el catálogo y si la lectura quedó completa.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ClientesConClave {
    pub filas: Vec<FilaDeCliente>,
    pub sin_ubicar: Vec<String>,
    pub completa: bool,
    /// Cuántos clientes del mes (servidor y nombre) se revisaron.
    pub clientes_del_mes: usize,
}

/// Los clientes con unidades en [`desde`, `hasta`] de cada servidor, cada uno con su clave real.
#[allow(clippy::too_many_arguments)]
pub async fn clientes_con_clave(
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
    let dims = dimensiones(dimension_de_servidor);
    let referencias: Vec<&str> = dims.iter().map(String::as_str).collect();
    let lectura = leer_completa(http, direccion_api, token, clave_del_cubo, &referencias, desde, hasta).await?;
    let filas: Vec<(Option<String>, Option<String>, f64)> = lectura
        .filas
        .into_iter()
        .map(|fila| (fila.valores[0].clone(), fila.valores[1].clone(), fila.unidades))
        .collect();
    let clientes = clientes_del_mes(&filas);

    let candidatas = claves_de_los_nombres(http, direccion_api, token, identificador, &clientes).await?;

    let mut servidores_de_clave: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for clave in claves_por_verificar(&clientes, &candidatas) {
        let servidores = servidores_que_vendieron(
            http,
            direccion_api,
            token,
            clave_del_cubo,
            dimension_de_servidor,
            &clave,
            desde,
            hasta,
        )
        .await?;
        servidores_de_clave.insert(clave, servidores);
    }

    let asignadas = asignar_claves(&clientes, &candidatas, &servidores_de_clave, formato);
    Ok(ClientesConClave {
        filas: asignadas.filas,
        sin_ubicar: asignadas.sin_ubicar,
        completa: lectura.completa,
        clientes_del_mes: clientes.len(),
    })
}

/// Las claves que el catálogo tiene para cada nombre de cliente del mes. Lo ya buscado se toma del caché.
async fn claves_de_los_nombres(
    http: &Client,
    direccion_api: &str,
    token: &str,
    identificador: &str,
    clientes: &[ClienteDelMes],
) -> Result<BTreeMap<String, Vec<String>>, String> {
    let nombre_de_cache = format!("clientes_claves_{identificador}");
    let mut candidatas: BTreeMap<String, Vec<String>> = crate::cache::leer(&nombre_de_cache, VIGENCIA_DEL_CATALOGO)
        .and_then(|texto| serde_json::from_str(&texto).ok())
        .unwrap_or_default();

    let nombres: BTreeSet<&str> = clientes
        .iter()
        .map(|cliente| cliente.descripcion.as_str())
        .filter(|nombre| nombre.trim() != CLAVE_SIN_CLIENTE)
        .collect();
    let mut buscados = 0usize;
    for nombre in nombres {
        if candidatas.contains_key(nombre) {
            continue;
        }
        let claves = claves_en_el_catalogo(http, direccion_api, token, nombre).await?;
        buscados += 1;
        if !claves.is_empty() {
            candidatas.insert(nombre.to_string(), claves);
        }
    }
    if buscados > 0 {
        if let Ok(texto) = serde_json::to_string(&candidatas) {
            crate::cache::guardar(&nombre_de_cache, &texto);
        }
    }
    Ok(candidatas)
}

/// Las claves de los miembros de Clientes cuyo nombre es exactamente `nombre`. La búsqueda del catálogo es «contiene»
/// y viene ordenada por nombre: se recorre hasta pasar de los miembros que coinciden.
async fn claves_en_el_catalogo(
    http: &Client,
    direccion_api: &str,
    token: &str,
    nombre: &str,
) -> Result<Vec<String>, String> {
    let direccion = format!("{}/members.php", direccion_api.trim_end_matches('/'));
    let mut coincidencias: Vec<(String, String)> = Vec::new();
    let buscado = normalizar(nombre);
    let mut pagina = 1u32;

    loop {
        let carga = pedir(
            http,
            &direccion,
            token,
            &[
                ("cube", SLUG_DEL_CUBO.to_string()),
                ("dimension", DIMENSION_DE_CLIENTES.to_string()),
                ("pageSize", TAMANO_DE_PAGINA.to_string()),
                ("currentPage", pagina.to_string()),
                ("search", nombre.to_string()),
            ],
        )
        .await?;

        let miembros = carga.pointer("/payload/members").and_then(Value::as_array).cloned().unwrap_or_default();
        for miembro in &miembros {
            let clave = miembro.get("key").and_then(Value::as_str).unwrap_or_default();
            let descripcion = miembro.get("description").and_then(Value::as_str).unwrap_or_default();
            if !clave.trim().is_empty() {
                coincidencias.push((clave.trim().to_string(), descripcion.to_string()));
            }
        }

        let total_de_paginas = carga
            .pointer("/payload/infoPagination/totalPages")
            .and_then(Value::as_u64)
            .unwrap_or(1) as u32;
        // Ya hay coincidencias y la página terminó en un nombre distinto: no hay más adelante.
        let termino_en_otro = miembros
            .last()
            .and_then(|ultimo| ultimo.get("description").and_then(Value::as_str))
            .is_some_and(|descripcion| normalizar(descripcion) != buscado);
        let hay_coincidencias = coincidencias.iter().any(|(_, descripcion)| normalizar(descripcion) == buscado);
        if pagina >= total_de_paginas || pagina >= MAXIMO_DE_PAGINAS || (hay_coincidencias && termino_en_otro) {
            break;
        }
        pagina += 1;
    }

    Ok(claves_con_la_descripcion(&coincidencias, nombre))
}

/// Los servidores donde esa clave de cliente tiene algún registro con unidades distintas de cero en el periodo.
#[allow(clippy::too_many_arguments)]
async fn servidores_que_vendieron(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    clave: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<BTreeSet<String>, String> {
    let dims = dimensiones(dimension_de_servidor);
    let referencias: Vec<&str> = dims.iter().map(String::as_str).collect();
    let filtro = json!({ "dimension": DIMENSION_DE_CLIENTES, "values": [clave], "by": "key" });
    let lectura = leer_filtrada(http, direccion_api, token, clave_del_cubo, &referencias, &[filtro], desde, hasta).await?;

    // Vendió en el servidor si tiene al menos un registro con unidades distintas de cero (sin sumar ni restar).
    let mut servidores: BTreeSet<String> = BTreeSet::new();
    for fila in lectura.filas {
        if let Some(servidor) = fila.valores[0].clone() {
            if unidades_distintas_de_cero(fila.unidades) {
                servidores.insert(servidor);
            }
        }
    }
    Ok(servidores)
}

/// GET con la pausa de siempre y reintentos ante 429 (demasiadas peticiones).
async fn pedir(http: &Client, direccion: &str, token: &str, consulta: &[(&str, String)]) -> Result<Value, String> {
    for intento in 1..=REINTENTOS {
        crate::red::pausa().await;
        let respuesta = http
            .get(direccion)
            .bearer_auth(token)
            .header(ACCEPT, "application/json")
            .query(consulta)
            .send()
            .await
            .map_err(|error| format!("error de red al leer las claves de Clientes: {error}"))?;

        let estado = respuesta.status();
        if estado == StatusCode::TOO_MANY_REQUESTS && intento < REINTENTOS {
            std::thread::sleep(Duration::from_secs(u64::from(3 * intento)));
            continue;
        }
        if !estado.is_success() {
            let texto = respuesta.text().await.unwrap_or_default();
            return Err(format!("claves de Clientes {estado}: {}", recortar(&texto)));
        }
        return respuesta
            .json::<Value>()
            .await
            .map_err(|error| format!("claves de Clientes con formato inválido: {error}"));
    }
    Err("las claves de Clientes siguieron recibiendo 429 tras los reintentos".to_string())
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
    fn las_dimensiones_son_servidor_y_clientes() {
        let dims = dimensiones("company");
        assert_eq!(dims[0], "company");
        assert_eq!(dims[1], "clientes");
    }
}
