//! Lectura de las claves (KEY) de los miembros de Clientes en el catálogo del cubo.

use std::collections::BTreeSet;

use reqwest::Client;
use reqwest::header::ACCEPT;
use serde_json::Value;

const TAMANO_DE_PAGINA: u32 = 500;
const MAXIMO_DE_PAGINAS: u32 = 20;

/// Claves distintas de los miembros de Clientes. Artus corta la lista en 5000
/// miembros; si hay más, esas claves no entran.
pub async fn claves_de_clientes(
    http: &Client,
    direccion_api: &str,
    token: &str,
    slug_del_cubo: &str,
) -> Result<Vec<String>, String> {
    let direccion = format!("{}/members.php", direccion_api.trim_end_matches('/'));
    let mut claves: BTreeSet<String> = BTreeSet::new();
    let mut pagina = 1u32;

    loop {
        crate::red::pausa().await;
        let respuesta = http
            .get(&direccion)
            .bearer_auth(token)
            .header(ACCEPT, "application/json")
            .query(&[
                ("cube", slug_del_cubo),
                ("dimension", "clientes"),
                ("pageSize", &TAMANO_DE_PAGINA.to_string()),
                ("currentPage", &pagina.to_string()),
            ])
            .send()
            .await
            .map_err(|error| format!("error de red al leer las claves de Clientes: {error}"))?;

        let estado = respuesta.status();
        if !estado.is_success() {
            let texto = respuesta.text().await.unwrap_or_default();
            return Err(format!("claves de Clientes {estado}: {}", recortar(&texto)));
        }
        let carga: Value = respuesta
            .json()
            .await
            .map_err(|error| format!("claves de Clientes con formato inválido: {error}"))?;

        for miembro in carga.pointer("/payload/members").and_then(Value::as_array).into_iter().flatten() {
            if let Some(clave) = miembro.get("key").and_then(Value::as_str) {
                let limpia = clave.trim();
                if !limpia.is_empty() {
                    claves.insert(limpia.to_string());
                }
            }
        }

        let total_de_paginas = carga
            .pointer("/payload/infoPagination/totalPages")
            .and_then(Value::as_u64)
            .unwrap_or(1) as u32;
        if pagina >= total_de_paginas || pagina >= MAXIMO_DE_PAGINAS {
            break;
        }
        pagina += 1;
    }

    Ok(claves.into_iter().collect())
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
