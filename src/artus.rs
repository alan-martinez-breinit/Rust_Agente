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
/// Nombre interno del cubo «Venta Servicio y Refacciones» en el catálogo.
pub const NOMBRE_DEL_CUBO_DE_SERVICIO: &str = "VentaServicioYRefacciones";
/// Identificador corto del cubo «Venta Servicio y Refacciones» en la API.
pub const SLUG_DEL_CUBO_DE_SERVICIO: &str = "venta-servicio-y-refacciones";
/// Nombre interno del cubo «Inventario Autos» en el catálogo.
pub const NOMBRE_DEL_CUBO_DE_INVENTARIO: &str = "InventarioAutos";
/// Identificador corto del cubo «Inventario Autos» en la API.
pub const SLUG_DEL_CUBO_DE_INVENTARIO: &str = "inventario-autos";
/// Dimensión Fec_finOP (valores `AAAA-MM-DD`): la fecha con la que se mide «Información actualizada» de Inventario Autos
/// cuando el cubo la trae.
pub const DIMENSION_DE_FIN_DE_OP: &str = "fec-finop";
/// Dimensión Fecha Entrada Inventario (valores `AAAA-MM-DD`): la fecha de respaldo de «Información actualizada» de
/// Inventario Autos cuando el cubo no trae Fec_finOP.
pub const DIMENSION_DE_ENTRADA_DE_INVENTARIO: &str = "fecha-entrada-inventario";
/// Dimensión de sucursal.
pub const DIMENSION_DE_SUCURSAL: &str = "sucursal";
/// Indicador de unidades en existencia del cubo Inventario Autos.
pub const INDICADOR_DE_EXISTENCIA: &str = "uds-existencia";
/// Identificador corto del cubo «Inventario Refacciones» en la API.
pub const SLUG_DEL_CUBO_DE_INVENTARIO_REFACCIONES: &str = "inventario-refacciones";
/// Indicador de existencia del cubo Inventario Refacciones (a diferencia de Inventario Autos, no lleva «uds-»).
pub const INDICADOR_DE_EXISTENCIA_DE_REFACCIONES: &str = "existencia";
/// Cubo «Objetivos Autos» (clave 30004 en Plasencia II).
pub const SLUG_DEL_CUBO_DE_OBJETIVO_AUTOS: &str = "objetivos-autos";
/// Indicador de unidades del objetivo al día del cubo «Objetivos Autos» (`obj-vta-uds-al-dia`).
pub const INDICADOR_DE_OBJETIVO_UDS: &str = "obj-vta-uds-al-dia";
/// Cubo «Objetivos Servicio» (clave 30007 en Plasencia II).
pub const SLUG_DEL_CUBO_DE_OBJETIVO_SERVICIO: &str = "objetivos-servicio";
/// Indicador de venta ($) del objetivo al día del cubo «Objetivos Servicio» (`obj-vta-al-dia`).
pub const INDICADOR_DE_OBJETIVO_SERVICIO: &str = "obj-vta-al-dia";
/// Cubo «Lealtad Predictivo» (clave 30023 en Plasencia II).
pub const SLUG_DEL_CUBO_DE_LEALTAD_PREDICTIVO: &str = "lealtad-predictivo";
/// Indicador de VINs del cubo «Lealtad Predictivo» (`cantidad-de-vins`): lo que se lee para saber qué filas existen.
pub const INDICADOR_DE_LEALTAD_PREDICTIVO: &str = "cantidad-de-vins";
/// Cubo «CxC» (clave 30010 en Plasencia II).
pub const SLUG_DEL_CUBO_DE_CXC: &str = "cxc";
/// Indicador de saldo del cubo «CxC» (`saldo`): lo que se lee para saber qué filas existen. Lo traen todos los clientes.
pub const INDICADOR_DE_CXC: &str = "saldo";
/// Dimensión Fecha de «CxC» (valores `AAAA-MM-DD`): con ella se mide «Información actualizada».
pub const DIMENSION_DE_FECHA_DE_CXC: &str = "fecha";
/// Cubo «Venta vs inventario»: en Artus se llama «Ventas vs Días Inv Mayor» (clave 30017, 30018 o 30023 según el cliente).
pub const SLUG_DEL_CUBO_DE_VENTA_VS_INVENTARIO: &str = "ventas-vs-dias-inv-mayor";
/// Indicador con el que se sabe qué filas existen en «Venta vs inventario» (unidades en inventario disponible).
pub const INDICADOR_DE_VENTA_VS_INVENTARIO: &str = "unidades-en-inventario-disp";
/// Cubo «Finanzas» (clave 30021 en Plasencia II).
pub const SLUG_DEL_CUBO_DE_FINANZAS: &str = "finanzas";
/// Indicador de saldo final del cubo «Finanzas»: con el que se sabe qué filas existen (saldo distinto de 0).
pub const INDICADOR_DE_FINANZAS: &str = "saldo-final";
/// Indicador de saldo mensual (movimiento del mes) de «Finanzas».
pub const INDICADOR_DE_SALDO_MENSUAL: &str = "saldo-mensual";
/// Indicador de saldo inicial (saldo con el que abre el mes) de «Finanzas».
pub const INDICADOR_DE_SALDO_INICIAL: &str = "saldo-inicial";
/// Indicador de Venta ($) del cubo de servicio y refacciones.
pub const INDICADOR_DE_VENTA: &str = "venta";
/// Dimensión de fecha (el `dia`).
pub const DIMENSION_DEL_DIA: &str = "dia";

/// Dimensiones del cubo que se está leyendo, tal como las tiene Artus para ese cliente.
static DIMENSIONES_DEL_CUBO: RwLock<Vec<(String, String)>> = RwLock::new(Vec::new());

/// Nombres alternos de una dimensión según el cubo: el primero que exista en el cubo gana.
/// Así «companias» y «compania», o «nuevousado» y «nuevo-usado», leen la misma dimensión en cada cliente.
const ALTERNOS: [(&str, &[&str]); 3] = [
    ("companias", &["companias", "compania", "razon-social"]),
    ("nuevousado", &["nuevousado", "nuevo-usado"]),
    // Unos cubos llaman a la versión del vehículo «version» y otros «version-del-vehiculo». Con el nombre canónico
    // solo, Homologación y Nulls quedaban sin evaluar en los cubos que usan el slug largo.
    ("version", &["version", "version-del-vehiculo"]),
];

/// Nombres que Artus muestra para una dimensión (sin acentos y en minúsculas), por si el slug del cubo es otro.
/// Ej.: la dimensión de compañías se llama «Compañía» en el cubo de algunos clientes.
/// La compañía nunca es «company»: ese es el servidor (ver `DIMENSIONES_DE_SERVIDOR`).
const POR_NOMBRE: [(&str, &[&str]); 1] = [("companias", &["compania", "companias", "razon social"])];

/// Dimensión de compañía de cada cliente, según la rúbrica de homologación. El cubo la llama «compania»,
/// «companias» o «razon social» (slug «razon-social») según el cliente.
const COMPANIA_POR_CLIENTE: &[(&str, &str)] = &[
    ("ACASA", "compania"),
    ("ADC", "companias"),
    ("AUTOPOLIS", "razon-social"),
    ("AUTOSUR", "razon-social"),
    ("BOURS", "companias"),
    ("BRAVO", "razon-social"),
    ("CAJEME", "companias"),
    ("CARMEN", "companias"),
    ("CAMPECHANA", "companias"),
    ("CESLO", "compania"),
    ("CHARUR", "compania"),
    ("CHESA", "razon-social"),
    ("CHEVRIO", "companias"),
    ("CONTINENTAL", "companias"),
    ("CR3", "companias"),
    ("DIFRENOSA", "companias"),
    ("FAME", "compania"),
    ("GASME", "compania"),
    ("GOCAR", "companias"),
    ("GPA", "companias"),
    ("GRUPO_CAR", "companias"),
    ("GRUPO_M", "razon-social"),
    ("GRUPO_RIO", "companias"),
    ("HONDA_TEC", "companias"),
    ("HUERPEL", "razon-social"),
    ("PEREGRINA", "compania"),
    ("PLASCENCIA_I", "compania"),
    ("PLASCENCIA_II", "compania"),
    ("REFRAN", "compania"),
    ("SONI", "companias"),
    ("SUNROAD", "companias"),
    ("TERSA", "companias"),
    ("VANGUARDIA", "companias"),
    ("ZAMA", "razon-social"),
    ("ZIGA", "razon-social"),
    ("ZMOTORS", "compania"),
];

/// Slug de la compañía del cliente que se está evaluando (`None` si el cliente no está en la tabla).
static COMPANIA_DEL_CLIENTE: RwLock<Option<String>> = RwLock::new(None);

/// Fija la dimensión de compañía del cliente que se va a evaluar, según la tabla de la rúbrica.
pub fn fijar_compania_del_cliente(identificador: &str) {
    let slug = COMPANIA_POR_CLIENTE
        .iter()
        .find(|(cliente, _)| cliente.eq_ignore_ascii_case(identificador))
        .map(|(_, slug)| slug.to_string());
    if let Ok(mut guardado) = COMPANIA_DEL_CLIENTE.write() {
        *guardado = slug;
    }
}

/// Guarda las dimensiones del cubo que se va a leer, como (slug, nombre) del esquema de cada cliente.
pub fn fijar_dimensiones_del_cubo(dimensiones: &[(String, String)]) {
    if let Ok(mut guardadas) = DIMENSIONES_DEL_CUBO.write() {
        *guardadas = dimensiones.to_vec();
    }
}

/// El nombre con el que el cubo actual conoce a una dimensión. Primero busca por slug (alternos); si ninguno
/// existe, busca la dimensión cuyo nombre en Artus coincide (p. ej. «Compañía»). Si no encuentra nada, devuelve
/// el nombre canónico tal cual.
pub fn slug_en_cubo(canonico: &str) -> String {
    let Ok(dimensiones) = DIMENSIONES_DEL_CUBO.read() else {
        return canonico.to_string();
    };
    // La compañía del cliente, según la rúbrica, manda si el cubo la trae con ese slug.
    if canonico == "companias" {
        if let Ok(compania) = COMPANIA_DEL_CLIENTE.read() {
            if let Some(slug) = compania.as_deref() {
                if dimensiones.iter().any(|(existente, _)| existente == slug) {
                    return slug.to_string();
                }
            }
        }
    }
    if let Some((_, alternos)) = ALTERNOS.iter().find(|(nombre, _)| *nombre == canonico) {
        if let Some(existente) = alternos.iter().find(|alterno| dimensiones.iter().any(|(slug, _)| slug == *alterno)) {
            return existente.to_string();
        }
    }
    if let Some((_, nombres)) = POR_NOMBRE.iter().find(|(nombre, _)| *nombre == canonico) {
        if let Some((slug, _)) = dimensiones.iter().find(|(_, nombre)| nombres.contains(&sin_acentos(nombre).as_str())) {
            return slug.clone();
        }
    }
    canonico.to_string()
}

/// Las dimensiones de `pedidas` que el cubo no tiene, cada una con el nombre que le da el esquema de ese cliente
/// (ver [`slug_en_cubo`]). Los criterios que leen las columnas por posición no deben descartar una dimensión que falta:
/// las siguientes se correrían un lugar. Con esta lista se avisa cuál falta y el criterio queda sin evaluar.
pub fn dimensiones_que_faltan(pedidas: &[&str], del_cubo: &[String]) -> Vec<String> {
    pedidas
        .iter()
        .filter(|canonico| {
            let real = slug_en_cubo(canonico);
            !del_cubo.iter().any(|existente| *existente == real)
        })
        .map(|canonico| canonico.to_string())
        .collect()
}

/// Minúsculas y sin acentos ni ñ, para comparar nombres de Artus («Compañía» → «compania»).
fn sin_acentos(texto: &str) -> String {
    texto
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            'ñ' => 'n',
            otro => otro,
        })
        .collect()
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
    let t = std::time::Instant::now();
    let resultado = catalogo_sin_traza(http, direccion_api, token).await;
    let detalle = match &resultado {
        Ok(texto) => Some(format!("{} cubos en el repositorio", extraer_cubos(texto).len())),
        Err(error) => Some(format!("error: {error}")),
    };
    crate::traza::registrar_paso("Catálogo de cubos (codegen.php)", t.elapsed(), detalle);
    resultado
}

async fn catalogo_sin_traza(http: &Client, direccion_api: &str, token: &str) -> Result<String, String> {
    let direccion = format!(
        "{}/codegen.php?lang=ts",
        direccion_api.trim_end_matches('/')
    );
    let respuesta = crate::red::enviar_con_reintentos(|| http.get(&direccion).bearer_auth(token))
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
    esquema_del_cubo(http, direccion_api, token, SLUG_DEL_CUBO).await
}

/// `GET schema.php?cube=<slug>`. `None` si el repositorio no tiene el cubo.
pub async fn esquema_del_cubo(
    http: &Client,
    direccion_api: &str,
    token: &str,
    slug_del_cubo: &str,
) -> Result<Option<EsquemaDelCubo>, String> {
    let t = std::time::Instant::now();
    let resultado = esquema_sin_traza(http, direccion_api, token, slug_del_cubo).await;
    let detalle = match &resultado {
        Ok(Some(esquema)) => format!(
            "{slug_del_cubo}: {} dimensiones, {} indicadores",
            esquema.dimensiones.len(),
            esquema.indicadores.len()
        ),
        Ok(None) => format!("{slug_del_cubo}: el repositorio no lo tiene"),
        Err(error) => format!("{slug_del_cubo}: error: {error}"),
    };
    crate::traza::registrar_paso("Acceso al cubo (schema.php)", t.elapsed(), Some(detalle));
    resultado
}

async fn esquema_sin_traza(
    http: &Client,
    direccion_api: &str,
    token: &str,
    slug_del_cubo: &str,
) -> Result<Option<EsquemaDelCubo>, String> {
    let direccion = format!(
        "{}/schema.php?cube={slug_del_cubo}",
        direccion_api.trim_end_matches('/')
    );
    let respuesta = crate::red::enviar_con_reintentos(|| {
        http.get(&direccion).bearer_auth(token).header(ACCEPT, "application/json")
    })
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

/// Lo que se vio de un servidor en la ventana: sus fechas de la dimensión (`AAAA/MM/DD` para `dia`,
/// `AAAA-MM-DD` para `fecha-entrada-inventario`, sin repetir) y la suma del indicador.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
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
    dias_por_servidor_con_indicador(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        INDICADOR_DE_UNIDADES,
        desde,
        hasta,
    )
    .await
}

/// Igual que [`dias_por_servidor`] pero sobre el indicador que se indique (p. ej. Venta ($) en servicio y refacciones).
#[allow(clippy::too_many_arguments)]
pub async fn dias_por_servidor_con_indicador(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    indicador: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<BTreeMap<String, ActividadDeServidor>, String> {
    actividad_por_servidor_y_fecha(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        DIMENSION_DEL_DIA,
        indicador,
        desde,
        hasta,
        false,
    )
    .await
}

/// Consulta paginada agrupada por servidor y una dimensión de fecha.
/// Devuelve servidor → fechas (sin repetir) y suma del indicador. Si `solo_con_valor`, ignora filas en 0.
#[allow(clippy::too_many_arguments)]
async fn actividad_por_servidor_y_fecha(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    dimension_de_fecha: &str,
    indicador: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
    solo_con_valor: bool,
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
            "dimensions": [dimension_de_servidor, dimension_de_fecha],
            "indicators": [indicador],
            "period": { "key": PERIODO_DIA, "start": inicio, "end": fin },
            "pageSize": TAMANO_DE_PAGINA,
            "currentPage": pagina,
        });

        let mut intento = 1;
        let (respuesta, espera, t_respuesta) = loop {
            let espera = crate::red::pausa().await;
            let t_respuesta = std::time::Instant::now();
            let respuesta = http
                .post(&direccion)
                .bearer_auth(token)
                .header(ACCEPT, "application/json")
                .json(&cuerpo)
                .send()
                .await
                .map_err(|error| format!("error de red en la consulta: {error}"))?;
            if respuesta.status() == StatusCode::TOO_MANY_REQUESTS && intento < crate::red::REINTENTOS_POR_429 {
                crate::traza::peticion(&cuerpo, intento, 429, None, espera, t_respuesta.elapsed());
                crate::red::esperar_por_429(intento).await;
                intento += 1;
                continue;
            }
            break (respuesta, espera, t_respuesta);
        };

        let estado = respuesta.status();
        if !estado.is_success() {
            let texto = respuesta.text().await.unwrap_or_default();
            crate::traza::peticion(&cuerpo, intento, estado.as_u16(), None, espera, t_respuesta.elapsed());
            return Err(format!("consulta {estado}: {}", recortar(&texto)));
        }
        let carga: Value = respuesta
            .json()
            .await
            .map_err(|error| format!("respuesta de la consulta con formato inválido: {error}"))?;
        crate::traza::peticion(&cuerpo, intento, estado.as_u16(), Some(&carga), espera, t_respuesta.elapsed());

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
            .position(|c| *c == dimension_de_fecha)
            .ok_or_else(|| format!("la respuesta no trae la columna «{dimension_de_fecha}»"))?;
        let posicion_unidades = columnas
            .iter()
            .position(|c| *c == indicador)
            .ok_or_else(|| format!("la respuesta no trae la columna «{indicador}»"))?;

        if let Some(filas) = carga.pointer("/payload/rows").and_then(Value::as_array) {
            for fila in filas {
                let servidor = texto_en(fila, posicion_servidor);
                let dia = texto_en(fila, posicion_dia);
                let valor = numero_en(fila.get(posicion_unidades));
                if solo_con_valor && valor == 0.0 {
                    continue;
                }
                if let (Some(servidor), Some(dia)) = (servidor, dia) {
                    dias.entry(servidor.to_string())
                        .or_default()
                        .insert(dia.to_string());
                    *unidades.entry(servidor.to_string()).or_insert(0.0) += valor;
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

    /// Las pruebas que tocan las dimensiones o la compañía del cliente comparten estado global; sin turno, una
    /// pisa a la otra y fallan de forma intermitente.
    static TURNO_GLOBAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn turno() -> std::sync::MutexGuard<'static, ()> {
        TURNO_GLOBAL.lock().unwrap_or_else(|envenenado| envenenado.into_inner())
    }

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
    fn la_dimension_de_companias_se_resuelve_por_su_nombre_en_artus() {
        let _turno = turno();
        // Este cubo no trae «companias» ni «compania», pero su dimensión se llama «Compañía».
        fijar_dimensiones_del_cubo(&[("dia".into(), "Día".into()), ("compania-cliente".into(), "Compañía".into())]);
        assert_eq!(slug_en_cubo("companias"), "compania-cliente");
        // Con el slug alterno, gana ese slug.
        fijar_dimensiones_del_cubo(&[("compania".into(), "Compañía".into())]);
        assert_eq!(slug_en_cubo("companias"), "compania");
        // Sin nada que coincida, se devuelve el nombre canónico.
        fijar_dimensiones_del_cubo(&[("dia".into(), "Día".into())]);
        assert_eq!(slug_en_cubo("companias"), "companias");
        // Sin estar en la tabla de clientes, «Razón Social» también es la compañía; «company» (servidor) nunca.
        fijar_compania_del_cliente("");
        fijar_dimensiones_del_cubo(&[("company".into(), "Company".into()), ("razon-social".into(), "Razón Social".into())]);
        assert_eq!(slug_en_cubo("companias"), "razon-social");
        fijar_dimensiones_del_cubo(&[("company".into(), "Company".into())]);
        assert_eq!(slug_en_cubo("companias"), "companias");
        // La tabla de la rúbrica manda: AUTOSUR usa «razon-social» para su compañía.
        fijar_dimensiones_del_cubo(&[("dia".into(), "Día".into()), ("razon-social".into(), "Razon Social".into())]);
        fijar_compania_del_cliente("AUTOSUR");
        assert_eq!(slug_en_cubo("companias"), "razon-social");
        // ACASA usa «compania», pero este cubo no la trae: la compañía es la que sí tenga («razon-social»).
        fijar_compania_del_cliente("ACASA");
        assert_eq!(slug_en_cubo("companias"), "razon-social");
        fijar_compania_del_cliente("");

        // Una dimensión con otro nombre en el cubo NO falta («companias» → «razon-social», «nuevousado» → «nuevo-usado»);
        // solo falta la que el cubo no trae con ningún nombre. Descartarla corría las columnas siguientes.
        fijar_dimensiones_del_cubo(&[
            ("servidor".into(), "Servidor".into()),
            ("razon-social".into(), "Razon Social".into()),
            ("nuevo-usado".into(), "Nuevo Usado".into()),
            ("sucursal".into(), "Sucursal".into()),
        ]);
        fijar_compania_del_cliente("AUTOSUR");
        let del_cubo: Vec<String> = ["servidor", "razon-social", "nuevo-usado", "sucursal"].iter().map(|s| s.to_string()).collect();
        let pedidas = ["servidor", "companias", "sucursal", "nuevousado", "vin"];
        assert_eq!(dimensiones_que_faltan(&pedidas, &del_cubo), vec!["vin".to_string()]);
        fijar_compania_del_cliente("");
    }

    #[test]
    fn la_version_del_vehiculo_encuentra_el_slug_largo() {
        let _turno = turno();
        // El cubo de AUTOPOLIS llama «version-del-vehiculo» a la versión: sin el alterno, Homologación y Nulls
        // quedaban sin evaluar por «al cubo le faltan dimensiones: version».
        fijar_dimensiones_del_cubo(&[("version-del-vehiculo".into(), "Version del Vehiculo".into())]);
        assert_eq!(slug_en_cubo("version"), "version-del-vehiculo");
        assert!(dimensiones_que_faltan(&["version"], &["version-del-vehiculo".to_string()]).is_empty());
        // Si el cubo sí trae «version», se queda con ese.
        fijar_dimensiones_del_cubo(&[("version".into(), "Versión".into()), ("version-del-vehiculo".into(), "Version del Vehiculo".into())]);
        assert_eq!(slug_en_cubo("version"), "version");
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
