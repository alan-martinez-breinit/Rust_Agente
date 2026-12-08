//! Llamadas HTTP al backend DCA para el Criterio 1.
//!
//! Única responsabilidad: hablar con `GET /api/etl/monitor` y
//! `GET /api/etl/monitor/options`, y devolver datos ya deserializados. No
//! decide calificaciones ni escribe archivos.

use std::collections::BTreeMap;

use reqwest::Client;
use reqwest::header::{ACCEPT, COOKIE, USER_AGENT};
use serde::Deserialize;

use crate::autenticacion::{
    AGENTE_DE_USUARIO_DEL_NAVEGADOR, AutenticacionDelBackend, NOMBRE_DE_LA_COOKIE_DE_SESION,
};

/// Nombre del cubo en el backend, tal como lo clasifica la tabla `ejecuciones`.
pub(crate) const CUBO_DE_VENTA_AUTOS: &str = "Venta Autos";
/// Tamaño de página que acepta el backend y tope de páginas por consulta.
const TAMANO_DE_PAGINA: u16 = 500;
const MAXIMO_DE_PAGINAS: u32 = 10;

/// Respuesta de `GET /api/etl/monitor`.
#[derive(Deserialize)]
pub(crate) struct RespuestaDeEjecuciones {
    #[serde(rename = "tasks")]
    pub(crate) tareas: Vec<TareaDeEjecucion>,
    #[serde(default)]
    pub(crate) total: usize,
}

/// Una ejecución de la tabla `ejecuciones`, con los campos que usa el criterio.
#[derive(Deserialize)]
pub(crate) struct TareaDeEjecucion {
    #[serde(default, rename = "execution_id")]
    pub(crate) identificador: Option<String>,
    #[serde(default, rename = "task_name")]
    pub(crate) nombre_de_la_tarea: Option<String>,
    #[serde(default, rename = "server")]
    pub(crate) servidor: Option<String>,
    /// DMS del que salió la ejecución (columna `source_system` del monitor).
    #[serde(default, rename = "source_system")]
    pub(crate) origen_dms: Option<String>,
    #[serde(default, rename = "finish_status")]
    pub(crate) estatus_de_terminacion: String,
    #[serde(default, rename = "is_running")]
    pub(crate) esta_en_curso: bool,
    #[serde(default, rename = "records_inserted")]
    pub(crate) registros_insertados: Option<i64>,
    #[serde(default, rename = "start_activity")]
    pub(crate) inicio_de_la_actividad: Option<String>,
    #[serde(default, rename = "last_activity")]
    pub(crate) ultima_actividad: Option<String>,
    #[serde(default, rename = "load_range_end")]
    pub(crate) fin_del_rango_de_carga: Option<String>,
}

/// Respuesta de `GET /api/etl/monitor/execution/{id}`.
#[derive(Deserialize)]
pub(crate) struct RespuestaDeLaEjecucion {
    #[serde(default, rename = "columns")]
    pub(crate) columnas: BTreeMap<String, serde_json::Value>,
}

/// DMS y ERP a los que apunta una ejecución.
#[derive(Default)]
pub(crate) struct UbicacionDeLaEjecucion {
    pub(crate) dms: Option<String>,
    pub(crate) erp: Option<String>,
}

/// Respuesta de `GET /api/etl/monitor/options`.
#[derive(Deserialize)]
struct RespuestaDeOpciones {
    #[serde(default)]
    accounts: Vec<String>,
    #[serde(default)]
    account_cubes: BTreeMap<String, Vec<String>>,
}

/// Lee las cuentas del monitor y los cubos que carga cada una.
pub(crate) async fn consultar_cuentas_del_backend(
    cliente_http: &Client,
    autenticacion: &AutenticacionDelBackend,
    token_de_sesion: &str,
) -> Result<(Vec<String>, BTreeMap<String, Vec<String>>), String> {
    let direccion = format!("{}/api/etl/monitor/options", autenticacion.direccion);
    let respuesta = cliente_http
        .get(&direccion)
        .header(USER_AGENT, AGENTE_DE_USUARIO_DEL_NAVEGADOR)
        .header(ACCEPT, "application/json")
        .header(COOKIE, cookie_de_sesion(token_de_sesion))
        .send()
        .await
        .map_err(|error| format!("Error de red al leer las cuentas ({direccion}): {error}"))?;

    let estado = respuesta.status();
    if !estado.is_success() {
        let cuerpo = respuesta.text().await.unwrap_or_default();
        return Err(format!(
            "El backend respondió {estado} al leer las cuentas: {}",
            recortar(&cuerpo)
        ));
    }

    let opciones: RespuestaDeOpciones = respuesta
        .json()
        .await
        .map_err(|error| format!("Respuesta de cuentas con formato inesperado: {error}"))?;
    Ok((opciones.accounts, opciones.account_cubes))
}

/// Lee todas las ejecuciones del cubo «Venta Autos» de una cuenta en el rango
/// indicado, paginando hasta agotar el total.
pub(crate) async fn consultar_ejecuciones_del_cubo(
    cliente_http: &Client,
    direccion_del_backend: &str,
    token_de_sesion: &str,
    cuenta: &str,
    inicio: &str,
    fin: &str,
) -> Result<Vec<TareaDeEjecucion>, String> {
    let direccion = format!("{direccion_del_backend}/api/etl/monitor");
    let cookie = cookie_de_sesion(token_de_sesion);
    let tamano_de_pagina = TAMANO_DE_PAGINA.to_string();

    let mut reunidas: Vec<TareaDeEjecucion> = Vec::new();
    let mut total: usize;
    let mut pagina: u32 = 1;

    loop {
        let numero_de_pagina = pagina.to_string();
        let respuesta = cliente_http
            .get(&direccion)
            .header(USER_AGENT, AGENTE_DE_USUARIO_DEL_NAVEGADOR)
            .header(ACCEPT, "application/json")
            .header(COOKIE, &cookie)
            .query(&[
                ("dateStart", inicio),
                ("dateEnd", fin),
                ("account", cuenta),
                ("cubes", CUBO_DE_VENTA_AUTOS),
                ("pageSize", tamano_de_pagina.as_str()),
                ("page", numero_de_pagina.as_str()),
            ])
            .send()
            .await
            .map_err(|error| format!("Error de red al leer las ejecuciones: {error}"))?;

        let estado = respuesta.status();
        if !estado.is_success() {
            let cuerpo = respuesta.text().await.unwrap_or_default();
            return Err(format!(
                "El backend respondió {estado} al leer las ejecuciones: {}",
                recortar(&cuerpo)
            ));
        }

        let lote: RespuestaDeEjecuciones = respuesta
            .json()
            .await
            .map_err(|error| format!("Respuesta de ejecuciones con formato inesperado: {error}"))?;

        let recibidas = lote.tareas.len();
        total = lote.total;
        reunidas.extend(lote.tareas);

        if recibidas == 0 || reunidas.len() >= total || pagina >= MAXIMO_DE_PAGINAS {
            break;
        }
        pagina += 1;
    }

    Ok(reunidas)
}

fn cookie_de_sesion(token_de_sesion: &str) -> String {
    format!("{NOMBRE_DE_LA_COOKIE_DE_SESION}={token_de_sesion}")
}

/// Lee el DMS y el ERP de una ejecución concreta.
///
/// El listado del monitor no los trae completos: hay que pedir la fila de
/// `ejecuciones` por su identificador. El DMS sale de la llave foránea
/// `id_dms` (la consulta del backend la resuelve como `dms_nombre` sobre la
/// tabla `dms`), y el ERP de `erp_nombre`. Se consulta una vez por tarea, con su
/// ejecución más reciente, porque ambos son propiedad de la tarea.
pub(crate) async fn consultar_ubicacion_de_la_ejecucion(
    cliente_http: &Client,
    direccion_del_backend: &str,
    token_de_sesion: &str,
    identificador_de_la_ejecucion: &str,
) -> Result<UbicacionDeLaEjecucion, String> {
    let direccion = format!("{direccion_del_backend}/api/etl/monitor/execution/{identificador_de_la_ejecucion}");
    let respuesta = cliente_http
        .get(&direccion)
        .header(USER_AGENT, AGENTE_DE_USUARIO_DEL_NAVEGADOR)
        .header(ACCEPT, "application/json")
        .header(COOKIE, cookie_de_sesion(token_de_sesion))
        .send()
        .await
        .map_err(|error| format!("Error de red al leer la ejecución: {error}"))?;

    let estado = respuesta.status();
    if !estado.is_success() {
        let cuerpo = respuesta.text().await.unwrap_or_default();
        return Err(format!(
            "El backend respondió {estado} al leer la ejecución: {}",
            recortar(&cuerpo)
        ));
    }

    let registro: RespuestaDeLaEjecucion = respuesta
        .json()
        .await
        .map_err(|error| format!("Respuesta de ejecución con formato inesperado: {error}"))?;

    Ok(UbicacionDeLaEjecucion {
        dms: texto_de_la_columna(&registro.columnas, "dms_nombre"),
        erp: texto_de_la_columna(&registro.columnas, "erp_nombre"),
    })
}

/// Texto no vacío de una columna de la fila de `ejecuciones`.
fn texto_de_la_columna(columnas: &BTreeMap<String, serde_json::Value>, nombre: &str) -> Option<String> {
    columnas
        .get(nombre)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|valor| !valor.is_empty())
        .map(str::to_string)
}

/// Catálogo del backend: ERP -> nombre de DMS, para resolver casos donde la
/// ejecución no trae `dms_nombre`/`erp_nombre`.
#[derive(Clone, Default)]
pub(crate) struct CatalogoDeErp {
    /// (nombre ERP normalizado, nombre ERP original, nombre DMS)
    erps: Vec<(String, String, String)>,
    /// nombres de DMS conocidos (normalizado, original)
    nombres_dms: Vec<(String, String)>,
}

impl CatalogoDeErp {
    /// Busca el DMS por nombre de ERP (coincidencia exacta normalizada).
    pub(crate) fn dms_por_erp(&self, nombre_erp: &str) -> Option<String> {
        let buscado = normalizar(nombre_erp);
        self.erps
            .iter()
            .find(|(erp_norm, _, _)| *erp_norm == buscado)
            .map(|(_, _, dms)| dms.clone())
    }

    /// Busca el ERP y DMS cuyo nombre aparece dentro del texto (p. ej. nombre de tarea).
    /// Elige la coincidencia más larga para evitar falsos positivos.
    pub(crate) fn resolver_por_texto(&self, texto: &str) -> Option<(String, String)> {
        let texto_norm = normalizar(texto);
        self.erps
            .iter()
            .filter(|(erp_norm, _, _)| !erp_norm.is_empty() && texto_norm.contains(erp_norm))
            .max_by_key(|(erp_norm, _, _)| erp_norm.len())
            .map(|(_, erp, dms)| (dms.clone(), erp.clone()))
    }

    /// Busca un DMS conocido cuyo nombre aparezca en el texto (último recurso, basado en catálogo real).
    pub(crate) fn dms_por_texto(&self, texto: &str) -> Option<String> {
        let texto_norm = normalizar(texto);
        self.nombres_dms
            .iter()
            .filter(|(dms_norm, _)| dms_norm.len() >= 3 && texto_norm.contains(dms_norm))
            .max_by_key(|(dms_norm, _)| dms_norm.len())
            .map(|(_, dms)| dms.clone())
    }
}

#[derive(Deserialize)]
struct RespuestaDeDms {
    #[serde(default)]
    items: Vec<ItemDms>,
}

#[derive(Deserialize)]
struct ItemDms {
    #[serde(default)]
    identifier: i64,
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct RespuestaDeErp {
    #[serde(default)]
    items: Vec<ItemErp>,
    #[serde(default)]
    total: usize,
}

#[derive(Deserialize)]
struct ItemErp {
    #[serde(default)]
    name: String,
    #[serde(default, rename = "dms_identifier")]
    identificador_dms: i64,
}

/// Carga el catálogo ERP->DMS desde el backend.
pub(crate) async fn consultar_catalogo_de_erp(
    cliente_http: &Client,
    direccion_del_backend: &str,
    token_de_sesion: &str,
) -> Result<CatalogoDeErp, String> {
    let cookie = cookie_de_sesion(token_de_sesion);

    // DMS: id -> nombre
    let direccion_dms = format!("{direccion_del_backend}/api/dms");
    let respuesta = cliente_http
        .get(&direccion_dms)
        .header(USER_AGENT, AGENTE_DE_USUARIO_DEL_NAVEGADOR)
        .header(ACCEPT, "application/json")
        .header(COOKIE, &cookie)
        .send()
        .await
        .map_err(|error| format!("Error de red al leer DMS ({direccion_dms}): {error}"))?;
    let estado = respuesta.status();
    if !estado.is_success() {
        let cuerpo = respuesta.text().await.unwrap_or_default();
        return Err(format!("El backend respondió {estado} al leer DMS: {}", recortar(&cuerpo)));
    }
    let dms: RespuestaDeDms = respuesta.json().await
        .map_err(|error| format!("Respuesta de DMS con formato inesperado: {error}"))?;
    let mut nombre_dms: BTreeMap<i64, String> = BTreeMap::new();
    let mut nombres_dms: Vec<(String, String)> = Vec::new();
    for item in dms.items {
        nombres_dms.push((normalizar(&item.name), item.name.clone()));
        nombre_dms.insert(item.identifier, item.name);
    }

    // ERPs (paginado)
    let mut erps: Vec<(String, String, String)> = Vec::new();
    let mut offset: usize = 0;
    loop {
        let direccion_erp = format!("{direccion_del_backend}/api/erp?limit=50&offset={offset}");
        let respuesta = cliente_http
            .get(&direccion_erp)
            .header(USER_AGENT, AGENTE_DE_USUARIO_DEL_NAVEGADOR)
            .header(ACCEPT, "application/json")
            .header(COOKIE, &cookie)
            .send()
            .await
            .map_err(|error| format!("Error de red al leer ERP ({direccion_erp}): {error}"))?;
        let estado = respuesta.status();
        if !estado.is_success() {
            let cuerpo = respuesta.text().await.unwrap_or_default();
            return Err(format!("El backend respondió {estado} al leer ERP: {}", recortar(&cuerpo)));
        }
        let pagina: RespuestaDeErp = respuesta.json().await
            .map_err(|error| format!("Respuesta de ERP con formato inesperado: {error}"))?;
        let recibidos = pagina.items.len();
        let total = pagina.total;
        for item in pagina.items {
            if let Some(dms) = nombre_dms.get(&item.identificador_dms) {
                erps.push((normalizar(&item.name), item.name, dms.clone()));
            }
        }
        offset += recibidos;
        if recibidos == 0 || offset >= total {
            break;
        }
    }

    Ok(CatalogoDeErp { erps, nombres_dms })
}

fn normalizar(texto: &str) -> String {
    texto
        .chars()
        .filter_map(|caracter| match caracter {
            'a'..='z' | 'A'..='Z' | '0'..='9' => Some(caracter.to_ascii_uppercase()),
            'á' | 'Á' => Some('A'),
            'é' | 'É' => Some('E'),
            'í' | 'Í' => Some('I'),
            'ó' | 'Ó' => Some('O'),
            'ú' | 'Ú' | 'ü' | 'Ü' => Some('U'),
            'ñ' | 'Ñ' => Some('N'),
            _ => None,
        })
        .collect()
}

fn recortar(texto: &str) -> String {
    let limpio = texto.trim();
    if limpio.chars().count() > 200 {
        let recortado: String = limpio.chars().take(200).collect();
        format!("{recortado}…")
    } else {
        limpio.to_string()
    }
}
