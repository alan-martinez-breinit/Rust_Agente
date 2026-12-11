//! Llamadas a la API de Artus de un cliente, ya autenticado: catálogo de cubos,
//! esquema del cubo Venta Autos y consulta paginada de servidores y días.
//! El login y las credenciales están en `auth`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::RwLock;

use chrono::NaiveDate;
use reqwest::header::ACCEPT;
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};

use crate::calendario::formato_iso;

/// Nombre interno del cubo en el catálogo (`codegen.php`).
pub const NOMBRE_DEL_CUBO: &str = "VentaAutos";
/// Identificador corto del cubo en la API.
pub const SLUG_DEL_CUBO: &str = "venta-autos";
/// Dimensión de fecha (el `dia`).
pub const DIMENSION_DEL_DIA: &str = "dia";

/// Dimensiones del cubo que se está leyendo, tal como las tiene Artus para ese cliente.
static DIMENSIONES_DEL_CUBO: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// Nombres alternos de una dimensión según el cubo: el primero que exista en el cubo gana.
/// Así «companias» y «compania», o «nuevousado» y «nuevo-usado», leen la misma dimensión en cada cliente.
const ALTERNOS: [(&str, &[&str]); 2] = [
    ("companias", &["companias", "compania"]),
    ("nuevousado", &["nuevousado", "nuevo-usado"]),
];

/// Guarda las dimensiones del cubo que se va a leer (se llama al cargar el esquema de cada cliente).
pub fn fijar_dimensiones_del_cubo(dimensiones: &[String]) {
    if let Ok(mut guardadas) = DIMENSIONES_DEL_CUBO.write() {
        *guardadas = dimensiones.to_vec();
    }
}

/// El nombre con el que el cubo actual conoce a una dimensión. Si no hay alterno, se devuelve tal cual.
pub fn slug_en_cubo(canonico: &str) -> String {
    let Ok(dimensiones) = DIMENSIONES_DEL_CUBO.read() else {
        return canonico.to_string();
    };
    if let Some((_, alternos)) = ALTERNOS.iter().find(|(nombre, _)| *nombre == canonico) {
        if let Some(existente) = alternos.iter().find(|alterno| dimensiones.iter().any(|d| d == *alterno)) {
            return existente.to_string();
        }
    }
    canonico.to_string()
}
/// Indicador de unidades vendidas netas.
pub const INDICADOR_DE_UNIDADES: &str = "uds-vendidas";
/// Nombres posibles de la dimensión de servidor (Company), según el repositorio.
pub const DIMENSIONES_DE_SERVIDOR: [&str; 3] = ["servidor", "company", "servidores"];

const TAMANO_DE_PAGINA: u32 = 1000;
const MAXIMO_DE_PAGINAS: u32 = 40;
/// Clave del periodo «día».
const PERIODO_DIA: u8 = 1;

/// Catálogo de cubos (`codegen.php?lang=ts`), como texto.
pub async fn catalogo(http: &Client, direccion_api: &str, token: &str) -> Result<String, String> {
    let direccion = format!(
        "{}/codegen.php?lang=ts",
        direccion_api.trim_end_matches('/')
    );
    let respuesta = http
        .get(&direccion)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|error| format!("error de red en el catálogo: {error}"))?;

    let estado = respuesta.status();
    let texto = respuesta.text().await.unwrap_or_default();
    if !estado.is_success() {
        return Err(format!("catálogo {estado}: {}", recortar(&texto)));
    }
    Ok(texto)
}

/// Un cubo del catálogo.
#[derive(Debug, Clone)]
pub struct CuboDelCatalogo {
    pub nombre: String,
    pub clave: u64,
    pub slug: String,
}

/// Extrae los cubos del catálogo. Las líneas de cubo tienen exactamente dos
/// espacios de sangría: `  Nombre: { clave: N, slug: "slug", ...`.
pub fn extraer_cubos(catalogo: &str) -> Vec<CuboDelCatalogo> {
    let mut cubos: Vec<CuboDelCatalogo> = catalogo.lines().filter_map(cubo_de_linea).collect();
    cubos.sort_by_key(|cubo| cubo.clave);
    cubos
}

fn cubo_de_linea(linea: &str) -> Option<CuboDelCatalogo> {
    let resto = linea.strip_prefix("  ")?;
    if resto.starts_with(' ') {
        return None; // dimensiones o indicadores (sangría de cuatro)
    }
    let (nombre, despues) = resto.split_once(": { clave: ")?;
    if nombre.is_empty() || !nombre.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    let (clave, despues) = despues.split_once(',')?;
    let clave: u64 = clave.trim().parse().ok()?;
    let slug = despues.trim_start().strip_prefix("slug: \"")?;
    let (slug, _) = slug.split_once('"')?;
    Some(CuboDelCatalogo {
        nombre: nombre.to_string(),
        clave,
        slug: slug.to_string(),
    })
}

/// Esquema del cubo Venta Autos: clave numérica, dimensiones e indicadores.
#[derive(Debug, Clone)]
pub struct EsquemaDelCubo {
    pub clave: i64,
    pub dimensiones: Vec<String>,
    pub indicadores: Vec<String>,
    /// Slug y nombre de cada dimensión, tal como aparecen en Artus.
    pub nombres_de_dimensiones: Vec<(String, String)>,
}

impl EsquemaDelCubo {
    /// Dimensión de servidor según el nombre que tenga en este repositorio.
    pub fn dimension_de_servidor(&self) -> Option<&str> {
        DIMENSIONES_DE_SERVIDOR
            .iter()
            .find(|candidata| self.dimensiones.iter().any(|d| d == *candidata))
            .copied()
    }
}

/// `GET schema.php?cube=venta-autos`. `None` si el repositorio no tiene el cubo.
pub async fn esquema_venta_autos(
    http: &Client,
    direccion_api: &str,
    token: &str,
) -> Result<Option<EsquemaDelCubo>, String> {
    let direccion = format!(
        "{}/schema.php?cube={SLUG_DEL_CUBO}",
        direccion_api.trim_end_matches('/')
    );
    let respuesta = http
        .get(&direccion)
        .bearer_auth(token)
        .header(ACCEPT, "application/json")
        .send()
        .await
        .map_err(|error| format!("error de red en el esquema: {error}"))?;

    let estado = respuesta.status();
    if estado == StatusCode::BAD_REQUEST || estado == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !estado.is_success() {
        let cuerpo = respuesta.text().await.unwrap_or_default();
        return Err(format!("esquema {estado}: {}", recortar(&cuerpo)));
    }

    let carga: Value = respuesta
        .json()
        .await
        .map_err(|error| format!("respuesta del esquema con formato inválido: {error}"))?;
    let Some(cubo) = carga
        .pointer("/payload/cubes/0")
        .filter(|cubo| cubo.is_object())
    else {
        return Ok(None);
    };

    Ok(Some(EsquemaDelCubo {
        clave: cubo.get("key").and_then(Value::as_i64).unwrap_or_default(),
        dimensiones: slugs_de(cubo.get("dimensions")),
        indicadores: slugs_de(cubo.get("indicators")),
        nombres_de_dimensiones: nombres_de(cubo.get("dimensions")),
    }))
}

fn nombres_de(lista: Option<&Value>) -> Vec<(String, String)> {
    lista
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let slug = item.get("slug").and_then(Value::as_str)?;
                    let nombre = item.get("name").and_then(Value::as_str).unwrap_or(slug);
                    Some((slug.to_string(), nombre.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn slugs_de(lista: Option<&Value>) -> Vec<String> {
    lista
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("slug").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Lo que se vio de un servidor en la ventana: sus días con unidades (`AAAA/MM/DD`, sin repetir) y sus unidades netas.
#[derive(Debug, Clone)]
pub struct ActividadDeServidor {
    pub dias: Vec<String>,
    pub unidades: i64,
}

/// Valor numérico de una celda: número o texto numérico; nulo o ilegible cuenta como 0.
fn numero_en(valor: Option<&Value>) -> f64 {
    match valor {
        Some(Value::Number(numero)) => numero.as_f64().unwrap_or(0.0),
        Some(Value::String(texto)) => texto.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// Consulta paginada de unidades vendidas netas por servidor y día, dentro de
/// [`desde`, `hasta`]. Devuelve servidor → días con unidades y unidades netas de la ventana.
pub async fn dias_por_servidor(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<BTreeMap<String, ActividadDeServidor>, String> {
    let direccion = format!("{}/query.php", direccion_api.trim_end_matches('/'));
    let inicio = formato_iso(desde);
    let fin = formato_iso(hasta);

    let mut dias: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut unidades: BTreeMap<String, f64> = BTreeMap::new();
    let mut pagina = 1u32;

    loop {
        let cuerpo = json!({
            "cubeKey": clave_del_cubo,
            "dimensions": [dimension_de_servidor, DIMENSION_DEL_DIA],
            "indicators": [INDICADOR_DE_UNIDADES],
            "period": { "key": PERIODO_DIA, "start": inicio, "end": fin },
            "pageSize": TAMANO_DE_PAGINA,
            "currentPage": pagina,
        });

        crate::red::pausa().await;
        let respuesta = http
            .post(&direccion)
            .bearer_auth(token)
            .header(ACCEPT, "application/json")
            .json(&cuerpo)
            .send()
            .await
            .map_err(|error| format!("error de red en la consulta: {error}"))?;

        let estado = respuesta.status();
        if !estado.is_success() {
            let texto = respuesta.text().await.unwrap_or_default();
            return Err(format!("consulta {estado}: {}", recortar(&texto)));
        }
        let carga: Value = respuesta
            .json()
            .await
            .map_err(|error| format!("respuesta de la consulta con formato inválido: {error}"))?;

        let columnas: Vec<&str> = carga
            .pointer("/payload/columns")
            .and_then(Value::as_array)
            .map(|cols| {
                cols.iter()
                    .filter_map(|c| c.get("slug").and_then(Value::as_str))
                    .collect()
            })
            .unwrap_or_default();
        let posicion_servidor = columnas
            .iter()
            .position(|c| *c == dimension_de_servidor)
            .ok_or_else(|| format!("la respuesta no trae la columna «{dimension_de_servidor}»"))?;
        let posicion_dia = columnas
            .iter()
            .position(|c| *c == DIMENSION_DEL_DIA)
            .ok_or_else(|| format!("la respuesta no trae la columna «{DIMENSION_DEL_DIA}»"))?;
        let posicion_unidades = columnas
            .iter()
            .position(|c| *c == INDICADOR_DE_UNIDADES)
            .ok_or_else(|| format!("la respuesta no trae la columna «{INDICADOR_DE_UNIDADES}»"))?;

        if let Some(filas) = carga.pointer("/payload/rows").and_then(Value::as_array) {
            for fila in filas {
                let servidor = texto_en(fila, posicion_servidor);
                let dia = texto_en(fila, posicion_dia);
                if let (Some(servidor), Some(dia)) = (servidor, dia) {
                    dias.entry(servidor.to_string())
                        .or_default()
                        .insert(dia.to_string());
                    *unidades.entry(servidor.to_string()).or_insert(0.0) +=
                        numero_en(fila.get(posicion_unidades));
                }
            }
        }

        let total_de_paginas = carga
            .pointer("/payload/infoPagination/totalPages")
            .and_then(Value::as_u64)
            .unwrap_or(1) as u32;
        if total_de_paginas > MAXIMO_DE_PAGINAS {
            return Err(format!(
                "la consulta tiene {total_de_paginas} páginas; el tope es {MAXIMO_DE_PAGINAS}"
            ));
        }
        if pagina >= total_de_paginas {
            break;
        }
        pagina += 1;
    }

    Ok(dias
        .into_iter()
        .map(|(servidor, dias)| {
            let unidades_netas = unidades.get(&servidor).copied().unwrap_or(0.0).round() as i64;
            let actividad = ActividadDeServidor {
                dias: dias.into_iter().collect(),
                unidades: unidades_netas,
            };
            (servidor, actividad)
        })
        .collect())
}

fn texto_en(fila: &Value, posicion: usize) -> Option<&str> {
    fila.get(posicion)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|texto| !texto.is_empty())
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
    fn extrae_cubos_del_catalogo() {
        let catalogo = "\
/* Repositorio: fbm_bmd_0255 */
export const Cubos = {
  VentaAutos: { clave: 30003, slug: \"venta-autos\", Dimensiones: {
    servidor: { slug: \"servidor\" },
  } },
  Cxc: { clave: 30010, slug: \"cxc\", Dimensiones: {
";
        let cubos = extraer_cubos(catalogo);
        assert_eq!(cubos.len(), 2);
        assert_eq!(cubos[0].nombre, "VentaAutos");
        assert_eq!(cubos[0].clave, 30003);
        assert_eq!(cubos[0].slug, "venta-autos");
        assert_eq!(cubos[1].nombre, "Cxc");
    }

    #[test]
    fn la_dimension_de_servidor_cae_a_company() {
        let esquema = EsquemaDelCubo {
            clave: 1,
            dimensiones: vec!["dia".into(), "company".into()],
            indicadores: vec![],
            nombres_de_dimensiones: vec![],
        };
        assert_eq!(esquema.dimension_de_servidor(), Some("company"));
    }
}
