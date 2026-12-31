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
use crate::lectura::{leer_completa, leer_completa_filtrada, leer_filtrada_con_indicador};
use crate::artus::INDICADOR_DE_UNIDADES;
use crate::venta_autos::prefijos_claves::claves::{
    ClienteDelMes, asignar_claves, claves_a_verificar_por_nombre, claves_con_la_descripcion, clientes_del_mes, es_nombre_na,
    lotes_de_verificacion, servidores_de_lote, servidores_de_lote_con_tipo,
    normalizar, unidades_distintas_de_cero, CLAVE_SIN_CLIENTE,
};
use crate::venta_autos::prefijos_claves::{FilaDeCliente, Formato, clave_valida};

/// Dimensión de clientes del cubo.
const DIMENSION_DE_CLIENTES: &str = "clientes";
/// Búsquedas de nombres en el catálogo que corren a la vez.
const BUSQUEDAS_EN_PARALELO: usize = 4;
/// Miembros por página del catálogo. La API devuelve como máximo 1000 por página.
const TAMANO_DE_PAGINA: u32 = 1000;
/// Páginas que se recorren buscando un nombre: la API corta el catálogo en 5000 miembros.
const MAXIMO_DE_PAGINAS: u32 = 5;
/// Páginas que se recorren para bajar el catálogo completo (5 × 1000 = el tope de la API).
const PAGINAS_DEL_CATALOGO: u32 = 5;
/// Largo mínimo de un token para usarlo como búsqueda compartida. Los cortos («DE», «LA») coinciden con miles de
/// nombres y no agrupan nada.
const LARGO_MINIMO_DEL_TOKEN: usize = 5;
const REINTENTOS: u32 = crate::red::REINTENTOS_POR_429;
/// Claves por consulta de verificación. Cada consulta lleva como mucho una clave por nombre (ver `lotes_de_verificacion`).
const CLAVES_POR_CONSULTA: usize = 200;
/// Cuánto vale lo guardado del catálogo. Resolver un nombre cuesta una petición y el límite es de 120 por minuto:
/// con cientos de clientes y refacciones, rehacerlo cada día cuesta minutos. El catálogo casi no cambia, así que
/// dura medio año; `RECARGAR_CATALOGO=si` lo ignora y vuelve a resolver todo.
const VIGENCIA_DEL_CATALOGO: Duration = Duration::from_secs(180 * 24 * 3600);
/// Nombres que Artus no reconoce: se recuerdan una semana para no volver a buscarlos en cada corrida.
const VIGENCIA_DE_SIN_CLAVE: Duration = Duration::from_secs(7 * 24 * 3600);
/// Búsquedas entre dos guardados del avance. Si la corrida se corta, se repite como mucho este número.
const BUSQUEDAS_ENTRE_COPIAS: usize = 50;

/// `RECARGAR_CATALOGO=si` descarta lo guardado y vuelve a resolver todos los nombres contra `members.php`.
pub fn recargar_el_catalogo() -> bool {
    matches!(
        std::env::var("RECARGAR_CATALOGO").ok().map(|valor| valor.trim().to_lowercase()).as_deref(),
        Some("si" | "sí" | "1" | "true" | "yes" | "verdadero")
    )
}

/// Qué se lee: el cubo, la dimensión cuya clave lleva el prefijo (Clientes o Refacción), el indicador y los filtros
/// fijos de la vista. Venta Autos usa [`Vista::autos`].
#[derive(Debug, Clone)]
pub struct Vista {
    pub slug_del_cubo: String,
    pub dimension: String,
    pub indicador: String,
    pub filtros: Vec<Value>,
    /// Prefijo del nombre del caché del catálogo.
    pub cache: String,
    pub es_autos: bool,
}

impl Vista {
    pub fn autos() -> Self {
        Self {
            slug_del_cubo: SLUG_DEL_CUBO.to_string(),
            dimension: DIMENSION_DE_CLIENTES.to_string(),
            indicador: INDICADOR_DE_UNIDADES.to_string(),
            filtros: Vec::new(),
            cache: "clientes_claves".to_string(),
            es_autos: true,
        }
    }
}

/// Dimensiones que se piden, en este orden: servidor y la dimensión de la clave.
#[allow(dead_code)]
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
    clientes_con_clave_de_vista(
        http, direccion_api, token, clave_del_cubo, dimension_de_servidor, desde, hasta, identificador, formato, &Vista::autos(),
    )
    .await
}

/// Igual que [`clientes_con_clave`] para la vista que se indique (otro cubo, otra dimensión, otros filtros).
#[allow(clippy::too_many_arguments)]
pub async fn clientes_con_clave_de_vista(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
    identificador: &str,
    formato: Formato,
    vista: &Vista,
) -> Result<ClientesConClave, String> {
    let referencias: Vec<&str> = vec![dimension_de_servidor, vista.dimension.as_str()];
    let lectura = if vista.es_autos {
        leer_completa(http, direccion_api, token, clave_del_cubo, &referencias, desde, hasta).await?
    } else {
        leer_completa_filtrada(
            http, direccion_api, token, clave_del_cubo, &vista.indicador, &vista.filtros, &referencias, desde, hasta,
        )
        .await?
    };
    let filas: Vec<(Option<String>, Option<String>, f64)> = lectura
        .filas
        .into_iter()
        .map(|fila| (fila.valores[0].clone(), fila.valores[1].clone(), fila.unidades))
        .collect();
    clientes_con_clave_de_lectura(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        desde,
        hasta,
        identificador,
        formato,
        vista,
        &filas,
        lectura.completa,
    )
    .await
}

/// Resuelve la clave de cada cliente del mes a partir de filas ya leídas (servidor, nombre, indicador): evita repetir
/// la lectura cuando dos vistas comparten la misma consulta.
#[allow(clippy::too_many_arguments)]
pub async fn clientes_con_clave_de_lectura(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
    identificador: &str,
    formato: Formato,
    vista: &Vista,
    filas: &[(Option<String>, Option<String>, f64)],
    completa: bool,
) -> Result<ClientesConClave, String> {
    let clientes = clientes_del_mes(filas);

    let candidatas = claves_de_los_nombres(http, direccion_api, token, identificador, &clientes, vista).await?;

    // Las claves de los nombres con más de una clave se verifican en lotes: una consulta sirve para varios nombres
    // (antes era una consulta por clave, y en GOCAR eran casi todas las peticiones de prefijos).
    let por_nombre = claves_a_verificar_por_nombre(&clientes, &candidatas, formato);
    let servidores_de_clave =
        servidores_de_claves(http, direccion_api, token, clave_del_cubo, dimension_de_servidor, &por_nombre, desde, hasta, vista)
            .await?;

    let asignadas = asignar_claves(&clientes, &candidatas, &servidores_de_clave, formato);
    Ok(ClientesConClave {
        filas: asignadas.filas,
        sin_ubicar: asignadas.sin_ubicar,
        completa,
        clientes_del_mes: clientes.len(),
    })
}

/// La misma respuesta, pero leída de una extracción que ya trae la **clave del cliente en cada fila** (dimensión
/// `clave-cliente`). Evita el catálogo: con cientos de clientes, resolver cada nombre a mano cuesta una petición
/// por nombre y el límite de Artus es de 120 por minuto.
///
/// Devuelve `None` si alguna fila con unidades no trae clave (el cubo no la tenga, o venga vacía): en ese caso hay
/// que resolver por catálogo, porque darlo por bueno dejaría clientes sin evaluar y el servidor saldría en 10 sin
/// motivo.
pub fn clientes_con_clave_de_la_base(filas: &[crate::lectura::Fila], formato: Formato) -> Option<ClientesConClave> {
    let mut claves_de_cada_cliente: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for fila in filas {
        if !unidades_distintas_de_cero(fila.unidades) {
            continue;
        }
        let servidor = fila.valores.first().cloned().flatten().unwrap_or_else(|| "(sin servidor)".to_string());
        let descripcion = fila.valores.get(1).cloned().flatten().unwrap_or_else(|| "(sin nombre)".to_string());
        let clave_de_la_fila = fila.valores.get(2).cloned().flatten().unwrap_or_default();
        let clave = if descripcion.trim() == CLAVE_SIN_CLIENTE {
            // Igual que en [`claves::claves_de`]: el cliente vacío de Artus no tiene clave propia y se evalúa tal cual.
            CLAVE_SIN_CLIENTE.to_string()
        } else if clave_de_la_fila.trim().is_empty() {
            return None;
        } else {
            clave_de_la_fila.trim().to_string()
        };
        claves_de_cada_cliente.entry((servidor, descripcion)).or_default().insert(clave);
    }
    let clientes_del_mes = claves_de_cada_cliente.len();
    let mut vistas: BTreeSet<(String, String)> = BTreeSet::new();
    let mut filas_del_criterio = Vec::new();
    for ((servidor, descripcion), claves) in claves_de_cada_cliente {
        for clave in claves {
            if !vistas.insert((servidor.clone(), clave.clone())) {
                continue;
            }
            filas_del_criterio.push(FilaDeCliente {
                servidor: Some(servidor.clone()),
                clave: Some(clave.clone()),
                advertencia: es_nombre_na(&descripcion) && clave_valida(&clave, formato),
            });
        }
    }
    if filas_del_criterio.is_empty() {
        return None;
    }
    Some(ClientesConClave {
        filas: filas_del_criterio,
        sin_ubicar: Vec::new(),
        completa: true,
        clientes_del_mes,
    })
}

/// Las claves que el catálogo tiene para cada nombre de cliente del mes.
///
/// El catálogo se pide de tres maneras, de la más barata a la más cara, porque cada petición cuenta: Artus acepta 120
/// por minuto y un cliente con cientos de nombres agota la ventana. Primero lo ya resuelto (caché de medio año);
/// después el **catálogo completo**, que son 5 peticiones y resuelve de golpe todos los nombres que caen en la cabeza
/// ordenada; luego **una búsqueda por token compartido**, que resuelve varios nombres a la vez; y solo lo que quede
/// se busca por su nombre completo, uno por uno.
async fn claves_de_los_nombres(
    http: &Client,
    direccion_api: &str,
    token: &str,
    identificador: &str,
    clientes: &[ClienteDelMes],
    vista: &Vista,
) -> Result<BTreeMap<String, Vec<String>>, String> {
    let nombre_de_cache = format!("{}_{identificador}", vista.cache);
    let nombre_del_catalogo = format!("{}_catalogo_{identificador}", vista.cache);
    let recargar = recargar_el_catalogo();
    let mut candidatas: BTreeMap<String, Vec<String>> = if recargar {
        BTreeMap::new()
    } else {
        crate::cache::leer(&nombre_de_cache, VIGENCIA_DEL_CATALOGO)
            .and_then(|texto| serde_json::from_str(&texto).ok())
            .unwrap_or_default()
    };

    let nombre_sin_clave = format!("{}_sin_clave_{identificador}", vista.cache);
    let mut sin_clave: BTreeSet<String> = if recargar {
        BTreeSet::new()
    } else {
        crate::cache::leer(&nombre_sin_clave, VIGENCIA_DE_SIN_CLAVE)
            .and_then(|texto| serde_json::from_str(&texto).ok())
            .unwrap_or_default()
    };

    let nombres: BTreeSet<&str> = clientes
        .iter()
        .map(|cliente| cliente.descripcion.as_str())
        .filter(|nombre| nombre.trim() != CLAVE_SIN_CLIENTE)
        .collect();
    let total_de_nombres = nombres.len();
    let pendientes: Vec<&str> = nombres
        .into_iter()
        .filter(|nombre| !candidatas.contains_key(*nombre) && !sin_clave.contains(*nombre))
        .collect();
    println!("    {}: {} nombres en caché, {} por resolver.", vista.cache, total_de_nombres - pendientes.len(), pendientes.len());
    if pendientes.is_empty() {
        return Ok(candidatas);
    }
    let peticiones_al_inicio = crate::red::peticiones();

    // El catálogo completo resuelve sin una petición por nombre. Si la descarga falla, se sigue por nombre: es más
    // lento, pero el criterio se evalúa igual.
    let guardado: BTreeMap<String, Vec<String>> = if recargar {
        BTreeMap::new()
    } else {
        crate::cache::leer(&nombre_del_catalogo, VIGENCIA_DEL_CATALOGO)
            .and_then(|texto| serde_json::from_str(&texto).ok())
            .unwrap_or_default()
    };
    let (catalogo, recien_descargado) = if guardado.is_empty() {
        match catalogo_completo(http, direccion_api, token, vista).await {
            Ok(mapa) => (mapa, true),
            Err(error) => {
                println!("  Aviso: no se pudo bajar el catálogo de {} ({error}); se busca nombre por nombre.", vista.dimension);
                (BTreeMap::new(), false)
            }
        }
    } else {
        (guardado, false)
    };

    if recien_descargado && !catalogo.is_empty() {
        if let Ok(texto) = serde_json::to_string(&catalogo) {
            crate::cache::guardar(&nombre_del_catalogo, &texto);
        }
    }

    let mut faltantes: Vec<&str> = Vec::new();
    for nombre in pendientes {
        match catalogo.get(&normalizar(nombre)).filter(|claves| !claves.is_empty()) {
            Some(claves) => {
                candidatas.insert(nombre.to_string(), claves.clone());
            }
            None => faltantes.push(nombre),
        }
    }

    // Lo que el catálogo no trajo, por token compartido: una búsqueda resuelve a todos los que llevan ese apellido.
    let mut tokens: Vec<(String, Vec<&str>)> = Vec::new();
    let mut por_buscar: Vec<&str> = faltantes.clone();
    loop {
        let Some((token, grupo)) = token_mas_compartido(&por_buscar) else { break };
        tokens.push((token.clone(), grupo.clone()));
        por_buscar.retain(|nombre| !grupo.contains(nombre));
    }

    let grupos_de_token = tokens.len();
    let mut primer_error: Option<String> = None;
    use futures_util::stream::{self, StreamExt};
    if !tokens.is_empty() {
        let resultados: Vec<(Vec<&str>, Result<Vec<(String, String)>, String>)> = stream::iter(tokens)
            .map(|(token_del_grupo, grupo)| async move {
                let miembros =
                    miembros_del_catalogo(http, direccion_api, token, vista, Some(&token_del_grupo), 1).await;
                (grupo, miembros)
            })
            .buffer_unordered(BUSQUEDAS_EN_PARALELO)
            .collect()
            .await;
        for (grupo, resultado) in resultados {
            match resultado {
                Ok(miembros) => {
                    for nombre in grupo {
                        let claves = claves_con_la_descripcion(&miembros, nombre);
                        if !claves.is_empty() {
                            candidatas.insert(nombre.to_string(), claves);
                        }
                    }
                }
                Err(error) => println!("  Aviso: una búsqueda por token falló: {error}"),
            }
        }
    }
    guardar_progreso(&nombre_de_cache, &nombre_sin_clave, &candidatas, &sin_clave);
    let por_buscar: Vec<&str> = faltantes.iter().copied().filter(|nombre| !candidatas.contains_key(*nombre)).collect();
    println!(
        "      catálogo: {} sin resolver; búsquedas por token: {} grupos; por nombre: {} ({} peticiones hasta aquí)",
        faltantes.len(),
        grupos_de_token,
        por_buscar.len(),
        crate::red::peticiones().saturating_sub(peticiones_al_inicio)
    );

    // Y lo que sigue faltando, por nombre completo. Al primer error se corta: seguir con los cientos que faltan,
    // cuando Artus ya respondió 429, solo alarga la corrida minutos sin cambiar el resultado.
    let mut busquedas = stream::iter(por_buscar)
        .map(|nombre| async move { (nombre, claves_en_el_catalogo(http, direccion_api, token, nombre, vista).await) })
        .buffer_unordered(BUSQUEDAS_EN_PARALELO);
    let mut desde_la_copia = 0usize;
    while let Some((nombre, resultado)) = busquedas.next().await {
        match resultado {
            Ok(claves) if !claves.is_empty() => {
                candidatas.insert(nombre.to_string(), claves);
            }
            Ok(_) => {
                sin_clave.insert(nombre.to_string());
            }
            Err(error) => {
                primer_error = Some(error);
                break;
            }
        }
        desde_la_copia += 1;
        if desde_la_copia >= BUSQUEDAS_ENTRE_COPIAS {
            guardar_progreso(&nombre_de_cache, &nombre_sin_clave, &candidatas, &sin_clave);
            desde_la_copia = 0;
        }
    }

    println!(
        "      búsquedas de nombres terminadas: {} peticiones en total para este cubo.",
        crate::red::peticiones().saturating_sub(peticiones_al_inicio)
    );
    // Lo encontrado se guarda aunque alguna búsqueda haya fallado: la siguiente corrida solo repite lo que falta.
    guardar_progreso(&nombre_de_cache, &nombre_sin_clave, &candidatas, &sin_clave);
    if let Some(error) = primer_error {
        return Err(error);
    }
    Ok(candidatas)
}

/// Guarda lo resuelto hasta ahora: las claves y los nombres que Artus no reconoce. Así una corrida cortada no repite
/// las búsquedas que ya hizo.
fn guardar_progreso(
    nombre_de_cache: &str,
    nombre_sin_clave: &str,
    candidatas: &BTreeMap<String, Vec<String>>,
    sin_clave: &BTreeSet<String>,
) {
    if let Ok(texto) = serde_json::to_string(candidatas) {
        crate::cache::guardar(nombre_de_cache, &texto);
    }
    if let Ok(texto) = serde_json::to_string(sin_clave) {
        crate::cache::guardar(nombre_sin_clave, &texto);
    }
}

/// El token que más nombres pendientes comparte, con esos nombres. `None` si ningún token lo comparten dos: entonces
/// no hay nada que agrupar y cada nombre se busca por separado.
fn token_mas_compartido<'a>(pendientes: &[&'a str]) -> Option<(String, Vec<&'a str>)> {
    let mut frecuencia: BTreeMap<String, Vec<&'a str>> = BTreeMap::new();
    for nombre in pendientes {
        for token in tokens_del_nombre(nombre) {
            let grupo = frecuencia.entry(token).or_default();
            if !grupo.contains(nombre) {
                grupo.push(nombre);
            }
        }
    }
    frecuencia.into_iter().max_by_key(|(_, grupo)| grupo.len()).filter(|(_, grupo)| grupo.len() > 1)
}

/// Los tokens con los que se puede buscar un nombre: palabras de cinco letras o más, sin acentos ni signos, para que
/// Artus las encuentre igual que el nombre completo.
fn tokens_del_nombre(nombre: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    for palabra in normalizar(nombre).split(|caracter: char| !caracter.is_ascii_alphanumeric()) {
        if palabra.len() >= LARGO_MINIMO_DEL_TOKEN && !tokens.iter().any(|token| token == palabra) {
            tokens.push(palabra.to_string());
        }
    }
    tokens
}


/// El catálogo del cubo por nombre normalizado, con sus claves: la cabeza ordenada que la API deja bajar
/// (`PAGINAS_DEL_CATALOGO` × 1000). Para los clientes cuyo catálogo cabe en ese tope, resolver cada nombre a mano
/// deja de ser necesario.
async fn catalogo_completo(
    http: &Client,
    direccion_api: &str,
    token: &str,
    vista: &Vista,
) -> Result<BTreeMap<String, Vec<String>>, String> {
    let miembros = miembros_del_catalogo(http, direccion_api, token, vista, None, PAGINAS_DEL_CATALOGO).await?;
    let mut catalogo: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (clave, descripcion) in miembros {
        let nombre = normalizar(&descripcion);
        if nombre.is_empty() {
            continue;
        }
        let claves = catalogo.entry(nombre).or_default();
        if !claves.contains(&clave) {
            claves.push(clave);
        }
    }
    Ok(catalogo)
}

/// Todos los miembros (clave, descripción) de una dimensión de un cubo, recorriendo las páginas del tope de Artus.
pub async fn miembros_del_cubo(
    http: &Client,
    direccion_api: &str,
    token: &str,
    slug_del_cubo: &str,
    dimension: &str,
) -> Result<Vec<(String, String)>, String> {
    let vista = Vista {
        slug_del_cubo: slug_del_cubo.to_string(),
        dimension: dimension.to_string(),
        indicador: String::new(),
        filtros: Vec::new(),
        cache: "miembros".to_string(),
        es_autos: false,
    };
    miembros_del_catalogo(http, direccion_api, token, &vista, None, PAGINAS_DEL_CATALOGO).await
}

/// Los miembros que devuelve `members.php` con esa búsqueda (o la cabeza del catálogo si no hay búsqueda), recorriendo
/// como mucho `maximo_de_paginas` páginas.
async fn miembros_del_catalogo(
    http: &Client,
    direccion_api: &str,
    token: &str,
    vista: &Vista,
    busqueda: Option<&str>,
    maximo_de_paginas: u32,
) -> Result<Vec<(String, String)>, String> {
    let mut miembros = Vec::new();
    let mut pagina = 1u32;
    loop {
        let (de_la_pagina, total_de_paginas) =
            pagina_del_catalogo(http, direccion_api, token, vista, pagina, busqueda).await?;
        let vacia = de_la_pagina.is_empty();
        miembros.extend(de_la_pagina);
        if vacia || pagina >= total_de_paginas || pagina >= maximo_de_paginas {
            break;
        }
        pagina += 1;
    }
    Ok(miembros)
}

/// Una página de `members.php`: los miembros como (clave, descripción) y cuántas páginas tiene la consulta.
async fn pagina_del_catalogo(
    http: &Client,
    direccion_api: &str,
    token: &str,
    vista: &Vista,
    pagina: u32,
    busqueda: Option<&str>,
) -> Result<(Vec<(String, String)>, u32), String> {
    let direccion = format!("{}/members.php", direccion_api.trim_end_matches('/'));
    let mut consulta = vec![
        ("cube", vista.slug_del_cubo.clone()),
        ("dimension", vista.dimension.clone()),
        ("pageSize", TAMANO_DE_PAGINA.to_string()),
        ("currentPage", pagina.to_string()),
    ];
    if let Some(texto) = busqueda {
        consulta.push(("search", texto.to_string()));
    }
    let carga = pedir(http, &direccion, token, &consulta).await?;

    let miembros: Vec<(String, String)> = carga
        .pointer("/payload/members")
        .and_then(Value::as_array)
        .map(|lista| {
            lista
                .iter()
                .filter_map(|miembro| {
                    let clave = miembro.get("key").and_then(Value::as_str).unwrap_or_default().trim();
                    let descripcion = miembro.get("description").and_then(Value::as_str).unwrap_or_default();
                    (!clave.is_empty()).then(|| (clave.to_string(), descripcion.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    let total_de_paginas = carga
        .pointer("/payload/infoPagination/totalPages")
        .and_then(Value::as_u64)
        .unwrap_or(1) as u32;
    Ok((miembros, total_de_paginas))
}

/// Las claves de los miembros de Clientes cuyo nombre es exactamente `nombre`. La búsqueda del catálogo es «contiene»
/// y viene ordenada por nombre: se recorre hasta pasar de los miembros que coinciden.
async fn claves_en_el_catalogo(
    http: &Client,
    direccion_api: &str,
    token: &str,
    nombre: &str,
    vista: &Vista,
) -> Result<Vec<String>, String> {
    let mut coincidencias: Vec<(String, String)> = Vec::new();
    let buscado = normalizar(nombre);
    let mut pagina = 1u32;

    loop {
        let (miembros, total_de_paginas) =
            pagina_del_catalogo(http, direccion_api, token, vista, pagina, Some(nombre)).await?;
        coincidencias.extend(miembros.iter().cloned());

        // Ya hay coincidencias y la página terminó en un nombre distinto: no hay más adelante.
        let termino_en_otro = miembros
            .last()
            .is_some_and(|(_, descripcion)| normalizar(descripcion) != buscado);
        let hay_coincidencias = coincidencias.iter().any(|(_, descripcion)| normalizar(descripcion) == buscado);
        if pagina >= total_de_paginas || pagina >= MAXIMO_DE_PAGINAS || (hay_coincidencias && termino_en_otro) {
            break;
        }
        pagina += 1;
    }

    Ok(claves_con_la_descripcion(&coincidencias, nombre))
}

/// Dos vistas que comparten dimensión y sub-tipo y solo cambian el tipo de venta (una filtra por SERVICIO, la otra no),
/// verificadas juntas. Una consulta por lote lleva la dimensión de tipo, así que de sus filas salen los servidores de
/// las dos: la vista con tipo suma solo sus tipos y la otra suma todos. Una ronda de verificación sirve a las dos en vez
/// de repetirse por cada una.
#[allow(clippy::too_many_arguments)]
pub async fn clientes_con_clave_de_vistas_con_tipo(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
    identificador: &str,
    formato: Formato,
    con_tipo: &Vista,
    sin_tipo: &Vista,
    dimension_de_tipo: &str,
    tipos_permitidos: &BTreeSet<String>,
) -> Result<(ClientesConClave, ClientesConClave), String> {
    let lectura_con = leer_completa_filtrada(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        &con_tipo.indicador,
        &con_tipo.filtros,
        &[dimension_de_servidor, con_tipo.dimension.as_str()],
        desde,
        hasta,
    )
    .await?;
    let lectura_sin = leer_completa_filtrada(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        &sin_tipo.indicador,
        &sin_tipo.filtros,
        &[dimension_de_servidor, sin_tipo.dimension.as_str()],
        desde,
        hasta,
    )
    .await?;

    let filas_con: Vec<(Option<String>, Option<String>, f64)> =
        lectura_con.filas.iter().map(|fila| (fila.valores[0].clone(), fila.valores[1].clone(), fila.unidades)).collect();
    let filas_sin: Vec<(Option<String>, Option<String>, f64)> =
        lectura_sin.filas.iter().map(|fila| (fila.valores[0].clone(), fila.valores[1].clone(), fila.unidades)).collect();
    let clientes_con = clientes_del_mes(&filas_con);
    let clientes_sin = clientes_del_mes(&filas_sin);
    let candidatas_con = claves_de_los_nombres(http, direccion_api, token, identificador, &clientes_con, con_tipo).await?;
    let candidatas_sin = claves_de_los_nombres(http, direccion_api, token, identificador, &clientes_sin, sin_tipo).await?;

    // Una sola verificación para las dos vistas: los nombres de cada una, con sus claves, en un mismo juego de rondas.
    let mut por_nombre = claves_a_verificar_por_nombre(&clientes_sin, &candidatas_sin, formato);
    for (nombre, claves) in claves_a_verificar_por_nombre(&clientes_con, &candidatas_con, formato) {
        let entrada = por_nombre.entry(nombre).or_default();
        entrada.extend(claves);
        entrada.sort();
        entrada.dedup();
    }
    let (servidores_con, servidores_sin) = servidores_de_claves_con_tipo(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        dimension_de_tipo,
        tipos_permitidos,
        &por_nombre,
        desde,
        hasta,
        con_tipo,
        sin_tipo,
    )
    .await?;

    let asignadas_con = asignar_claves(&clientes_con, &candidatas_con, &servidores_con, formato);
    let asignadas_sin = asignar_claves(&clientes_sin, &candidatas_sin, &servidores_sin, formato);
    Ok((
        ClientesConClave {
            filas: asignadas_con.filas,
            sin_ubicar: asignadas_con.sin_ubicar,
            completa: lectura_con.completa,
            clientes_del_mes: clientes_con.len(),
        },
        ClientesConClave {
            filas: asignadas_sin.filas,
            sin_ubicar: asignadas_sin.sin_ubicar,
            completa: lectura_sin.completa,
            clientes_del_mes: clientes_sin.len(),
        },
    ))
}

/// Los servidores de las dos vistas para cada clave, verificando los lotes en paralelo (ver
/// [`clientes_con_clave_de_vistas_con_tipo`]).
#[allow(clippy::too_many_arguments)]
async fn servidores_de_claves_con_tipo(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    dimension_de_tipo: &str,
    tipos_permitidos: &BTreeSet<String>,
    por_nombre: &BTreeMap<String, Vec<String>>,
    desde: NaiveDate,
    hasta: NaiveDate,
    con_tipo: &Vista,
    sin_tipo: &Vista,
) -> Result<(BTreeMap<String, BTreeSet<String>>, BTreeMap<String, BTreeSet<String>>), String> {
    use futures_util::stream::{self, StreamExt};
    let lotes = lotes_de_verificacion(por_nombre, CLAVES_POR_CONSULTA);
    let total_de_claves: usize = lotes.iter().map(Vec::len).sum();
    let peticiones_al_inicio = crate::red::peticiones();
    let resultados: Vec<Result<(BTreeMap<String, BTreeSet<String>>, BTreeMap<String, BTreeSet<String>>, bool), String>> =
        stream::iter(lotes.iter().map(|lote| async move {
            verificar_lote_con_tipo(
                http,
                direccion_api,
                token,
                clave_del_cubo,
                dimension_de_servidor,
                dimension_de_tipo,
                tipos_permitidos,
                lote,
                desde,
                hasta,
                con_tipo,
                sin_tipo,
            )
            .await
        }))
        .buffered(crate::lectura::SIMULTANEAS)
        .collect()
        .await;

    let mut con = BTreeMap::new();
    let mut sin = BTreeMap::new();
    let mut lotes_por_clave = 0usize;
    for resultado in resultados {
        let (servidores_con, servidores_sin, por_clave) = resultado?;
        if por_clave {
            lotes_por_clave += 1;
        }
        con.extend(servidores_con);
        sin.extend(servidores_sin);
    }
    println!(
        "      verificación conjunta de refacciones: {total_de_claves} claves en {} lotes ({lotes_por_clave} resueltos clave por clave); {} peticiones.",
        lotes.len(),
        crate::red::peticiones().saturating_sub(peticiones_al_inicio)
    );
    Ok((con, sin))
}

/// Un lote de la verificación conjunta: una consulta con la dimensión de tipo; si falla o queda incompleta, cada
/// clave se verifica por cada vista, como antes.
#[allow(clippy::too_many_arguments)]
async fn verificar_lote_con_tipo(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    dimension_de_tipo: &str,
    tipos_permitidos: &BTreeSet<String>,
    lote: &[(String, String)],
    desde: NaiveDate,
    hasta: NaiveDate,
    con_tipo: &Vista,
    sin_tipo: &Vista,
) -> Result<(BTreeMap<String, BTreeSet<String>>, BTreeMap<String, BTreeSet<String>>, bool), String> {
    let claves: Vec<String> = lote.iter().map(|(clave, _)| clave.clone()).collect();
    let referencias: Vec<&str> = vec![dimension_de_servidor, sin_tipo.dimension.as_str(), dimension_de_tipo];
    let mut filtros = sin_tipo.filtros.clone();
    filtros.push(json!({ "dimension": sin_tipo.dimension, "values": claves, "by": "key" }));
    match leer_filtrada_con_indicador(http, direccion_api, token, clave_del_cubo, &sin_tipo.indicador, &referencias, &filtros, desde, hasta)
        .await
    {
        Ok(lectura) if lectura.completa => {
            let filas: Vec<(Option<String>, Option<String>, Option<String>, f64)> = lectura
                .filas
                .into_iter()
                .map(|fila| (fila.valores[0].clone(), fila.valores[1].clone(), fila.valores[2].clone(), fila.unidades))
                .collect();
            Ok((
                servidores_de_lote_con_tipo(&filas, lote, Some(tipos_permitidos)),
                servidores_de_lote_con_tipo(&filas, lote, None),
                false,
            ))
        }
        _ => {
            let mut con = BTreeMap::new();
            let mut sin = BTreeMap::new();
            for clave in claves {
                let del_con =
                    servidores_que_vendieron(http, direccion_api, token, clave_del_cubo, dimension_de_servidor, &clave, desde, hasta, con_tipo)
                        .await?;
                let del_sin =
                    servidores_que_vendieron(http, direccion_api, token, clave_del_cubo, dimension_de_servidor, &clave, desde, hasta, sin_tipo)
                        .await?;
                con.insert(clave.clone(), del_con);
                sin.insert(clave, del_sin);
            }
            Ok((con, sin, true))
        }
    }
}

/// Los servidores donde cada clave vendió, verificando los lotes de `lotes_de_verificacion` en paralelo. Un lote que
/// falla o viene incompleto se verifica clave por clave (ver [`servidores_que_vendieron`]): el resultado es el mismo y
/// solo cambia cuántas consultas cuesta.
#[allow(clippy::too_many_arguments)]
async fn servidores_de_claves(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    por_nombre: &BTreeMap<String, Vec<String>>,
    desde: NaiveDate,
    hasta: NaiveDate,
    vista: &Vista,
) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    use futures_util::stream::{self, StreamExt};
    let lotes = lotes_de_verificacion(por_nombre, CLAVES_POR_CONSULTA);
    let total_de_claves: usize = lotes.iter().map(Vec::len).sum();
    let peticiones_al_inicio = crate::red::peticiones();
    let resultados: Vec<Result<(BTreeMap<String, BTreeSet<String>>, bool), String>> = stream::iter(lotes.iter().map(|lote| async move {
        verificar_lote(http, direccion_api, token, clave_del_cubo, dimension_de_servidor, lote, desde, hasta, vista).await
    }))
    .buffered(crate::lectura::SIMULTANEAS)
    .collect()
    .await;

    let mut servidores_de_clave = BTreeMap::new();
    let mut lotes_por_clave = 0usize;
    for resultado in resultados {
        let (servidores, por_clave) = resultado?;
        if por_clave {
            lotes_por_clave += 1;
        }
        servidores_de_clave.extend(servidores);
    }
    println!(
        "      verificación de claves: {total_de_claves} claves en {} lotes ({lotes_por_clave} resueltos clave por clave); {} peticiones.",
        lotes.len(),
        crate::red::peticiones().saturating_sub(peticiones_al_inicio)
    );
    Ok(servidores_de_clave)
}

/// Un lote de verificación: una consulta con todas sus claves; si falla o queda incompleta, clave por clave.
#[allow(clippy::too_many_arguments)]
async fn verificar_lote(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    lote: &[(String, String)],
    desde: NaiveDate,
    hasta: NaiveDate,
    vista: &Vista,
) -> Result<(BTreeMap<String, BTreeSet<String>>, bool), String> {
    let claves: Vec<String> = lote.iter().map(|(clave, _)| clave.clone()).collect();
    let referencias: Vec<&str> = vec![dimension_de_servidor, vista.dimension.as_str()];
    let mut filtros = vista.filtros.clone();
    filtros.push(json!({ "dimension": vista.dimension, "values": claves, "by": "key" }));
    match leer_filtrada_con_indicador(http, direccion_api, token, clave_del_cubo, &vista.indicador, &referencias, &filtros, desde, hasta)
        .await
    {
        Ok(lectura) if lectura.completa => {
            let filas: Vec<(Option<String>, Option<String>, f64)> =
                lectura.filas.into_iter().map(|fila| (fila.valores[0].clone(), fila.valores[1].clone(), fila.unidades)).collect();
            Ok((servidores_de_lote(&filas, lote), false))
        }
        _ => {
            let mut resultado = BTreeMap::new();
            for clave in claves {
                let servidores =
                    servidores_que_vendieron(http, direccion_api, token, clave_del_cubo, dimension_de_servidor, &clave, desde, hasta, vista)
                        .await?;
                resultado.insert(clave, servidores);
            }
            Ok((resultado, true))
        }
    }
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
    vista: &Vista,
) -> Result<BTreeSet<String>, String> {
    let referencias: Vec<&str> = vec![dimension_de_servidor, vista.dimension.as_str()];
    let mut filtros = vista.filtros.clone();
    filtros.push(json!({ "dimension": vista.dimension, "values": [clave], "by": "key" }));
    let lectura =
        leer_filtrada_con_indicador(http, direccion_api, token, clave_del_cubo, &vista.indicador, &referencias, &filtros, desde, hasta).await?;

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
            crate::red::esperar_por_429(intento).await;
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

    /// Una fila de la base ancha: servidor, nombre del cliente y su clave.
    fn fila(servidor: &str, cliente: &str, clave: &str, unidades: f64) -> crate::lectura::Fila {
        crate::lectura::Fila {
            valores: vec![Some(servidor.to_string()), Some(cliente.to_string()), Some(clave.to_string())],
            unidades,
            mas: Vec::new(),
        }
    }

    #[test]
    fn la_clave_de_la_fila_evita_el_catalogo() {
        let filas = vec![
            fila("ACASA", "ANA LOPEZ", "S01-70035", 1.0),
            fila("ACASA", "ANA LOPEZ", "S01-70035", 2.0),
            fila("ACASA", "LUIS DIAZ", "75189", 1.0),
            fila("ACASA", "SIN VENTA", "12345", 0.0),
        ];
        let clientes = clientes_con_clave_de_la_base(&filas, Formato::AlInicio).expect("sale de la base");

        // El cliente repetido por día cuenta una sola vez; el de unidades 0 no es cliente del mes.
        assert_eq!(clientes.clientes_del_mes, 2);
        assert_eq!(clientes.filas.len(), 2);
        assert!(clientes.sin_ubicar.is_empty());
        assert!(clientes.completa);
        let claves: Vec<&str> = clientes.filas.iter().filter_map(|f| f.clave.as_deref()).collect();
        assert!(claves.contains(&"S01-70035"));
        assert!(claves.contains(&"75189"));
    }

    #[test]
    fn una_fila_sin_clave_obliga_a_usar_el_catalogo() {
        // Si el cubo no trae la clave en alguna fila, darlo por bueno dejaría ese cliente sin evaluar: se devuelve
        // None para que se resuelva por catálogo, como antes.
        let filas = vec![fila("ACASA", "ANA LOPEZ", "", 1.0)];
        assert!(clientes_con_clave_de_la_base(&filas, Formato::AlInicio).is_none());
    }

    #[test]
    fn un_nombre_na_con_clave_valida_pasa_con_advertencia() {
        let filas = vec![fila("ACASA", "NA", "S15-NA1", 1.0), fila("ACASA", "NA", "S15-NA2", 1.0)];
        let clientes = clientes_con_clave_de_la_base(&filas, Formato::AlInicio).expect("sale de la base");
        assert_eq!(clientes.filas.len(), 2);
        assert!(clientes.filas.iter().all(|f| f.advertencia));
    }

    #[test]
    fn el_token_de_busqueda_ignora_palabras_cortas_y_signos() {
        // Las palabras cortas coinciden con miles de nombres y no agrupan nada; los signos no se buscan.
        assert_eq!(tokens_del_nombre("JORGE HERNANDEZ"), vec!["JORGE".to_string(), "HERNANDEZ".to_string()]);
        assert_eq!(tokens_del_nombre("JOSE DE LA CRUZ"), Vec::<String>::new());
        // Los acentos y las comillas no forman parte del token con el que se busca.
        assert_eq!(tokens_del_nombre("\"ANGEL MUÑOZ\" TREVIÑO"), vec!["ANGEL".to_string(), "TREVI".to_string()]);
        assert_eq!(tokens_del_nombre("ANA LOPEZ"), vec!["LOPEZ".to_string()]);
    }

    #[test]
    fn el_token_mas_compartido_junta_a_los_que_llevan_el_mismo_apellido() {
        let pendientes = ["ANA HERNANDEZ RUIZ", "LUIS HERNANDEZ SOTO", "MARIA SOLIS", "PEDRO SOLIS"];
        // Con dos y dos, gana el primero que aparezca al ordenar; lo importante es que agrupa de a dos.
        let (_, grupo) = token_mas_compartido(&pendientes).expect("hay un apellido compartido");
        assert_eq!(grupo.len(), 2);
        assert!(grupo.contains(&"ANA HERNANDEZ RUIZ") || grupo.contains(&"MARIA SOLIS"));
    }

    #[test]
    fn sin_apellido_compartido_no_hay_nada_que_agrupar() {
        let pendientes = ["ANA LOPEZ", "LUIS PEREZ"];
        assert!(token_mas_compartido(&pendientes).is_none());
    }
}
