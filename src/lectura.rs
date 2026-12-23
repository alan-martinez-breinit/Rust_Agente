//! Lectura exacta de filas de `query.php`.
//!
//! Artus corta cada consulta en 5000 filas y lo avisa con `totalExact: false`. Una
//! lectura cortada deja fuera datos sin que se note, así que aquí se reparte:
//! 1. se pide el periodo completo;
//! 2. si Artus lo corta, se pide servidor por servidor (filtro por descripción);
//! 3. si un servidor sigue cortado, se parte su periodo por la mitad y solo se sigue partiendo lo que sigue cortado
//!    (antes era día por día: un año de Finanzas eran 365 peticiones, casi todas de días sin filas).
//!
//! Lo que aun así no cabe se marca como incompleto (`completa: false`) y no se
//! presenta como si estuviera completo.

use std::collections::BTreeSet;
use std::path::Path;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::{Days, NaiveDate};
use futures_util::future::join;
use futures_util::{StreamExt, stream};
use reqwest::{Client, StatusCode};
use reqwest::header::ACCEPT;
use serde_json::{Value, json};

use crate::artus::INDICADOR_DE_UNIDADES;
use crate::base_ancha::BaseAncha;
use crate::calendario::formato_iso;

const TAMANO_DE_PAGINA: u32 = 1000;
/// Páginas que se leen por consulta: 5 × 1000 = el tope de 5000 filas de Artus.
const MAXIMO_DE_PAGINAS: u32 = 5;
/// Clave del periodo «día».
const PERIODO_DIA: u8 = 1;
const REINTENTOS: u32 = crate::red::REINTENTOS_POR_429;
/// Intentos ante un error de red (corte o tiempo agotado) antes de dar la consulta por fallida.
const REINTENTOS_DE_RED: u32 = 3;
/// Peticiones que se aceptan para repartir una lectura que Artus cortó (por servidor y, si hace falta, por día).
/// Cuando el reparto pide más, se abandona: es preferible que cada criterio lea lo suyo —angosto y exacto— a
/// encadenar decenas de peticiones día por día con el límite de 120 por minuto.
const MAXIMO_AL_REPARTIR: usize = 12;
/// Consultas de un reparto que van en vuelo a la vez. El limitador global (`red::pausa`) sigue repartiendo los
/// arranques a 120 por minuto; esto solo traslapa la espera de la respuesta de cada consulta.
pub const SIMULTANEAS: usize = 6;

/// Una fila: el valor de cada dimensión pedida (en orden) y las unidades.
#[derive(Debug, Clone)]
pub struct Fila {
    pub valores: Vec<Option<String>>,
    /// El primer indicador pedido (las unidades, o Venta ($)).
    pub unidades: f64,
    /// Los demás indicadores pedidos, en orden (solo en la extracción ancha).
    pub mas: Vec<f64>,
}

/// Resultado de leer un periodo: `completa` es falso si algo no cupo.
#[derive(Debug, Clone)]
pub struct Lectura {
    pub filas: Vec<Fila>,
    /// `false` si alguna parte llegó al tope de Artus y no se pudo repartir más.
    pub completa: bool,
}

/// Una consulta suelta: sus filas y si Artus la dio exacta.
#[derive(Clone)]
struct Pagina {
    filas: Vec<Fila>,
    exacta: bool,
}

struct Consulta<'a> {
    http: &'a Client,
    direccion: String,
    token: &'a str,
    clave_del_cubo: i64,
    /// Indicadores que se piden (unidades vendidas netas; Venta ($) en servicio y refacciones).
    indicadores: Vec<&'a str>,
}

/// Base temporal de la corrida: una sola lectura del mes con todas las dimensiones que usan los criterios.
/// Mientras está activa, [`leer_completa`] resuelve cada criterio desde aquí (sumando unidades por grupo) y no
/// vuelve a consultar Artus.
pub struct Extraccion {
    pub clave_del_cubo: i64,
    pub desde: NaiveDate,
    pub hasta: NaiveDate,
    pub indicadores: Vec<String>,
    /// Dimensiones tal como las tiene el cubo (slugs). La primera es la de servidor.
    pub dimensiones: Vec<String>,
    pub filas: Vec<Fila>,
    /// `false` si la lectura de Artus quedó incompleta.
    pub completa: bool,
}

static BASE_TEMPORAL: Mutex<Option<BaseAncha>> = Mutex::new(None);

/// Lecturas ya hechas a Artus en esta evaluación (cliente × cubo), por consulta exacta (cubo, indicadores, dimensiones,
/// filtros y periodo): si un criterio pide lo mismo que otro ya leyó, sale de aquí y no se vuelve a pedir.
static LECTURAS_HECHAS: Mutex<Option<std::collections::HashMap<String, Pagina>>> = Mutex::new(None);

/// Vacía las lecturas guardadas. Se llama al empezar cada cliente y cubo, para no mezclar datos de otro.
pub fn reiniciar_lecturas_hechas() {
    if let Ok(mut hechas) = LECTURAS_HECHAS.lock() {
        *hechas = None;
    }
}

/// Hace una sola lectura del periodo con `dimensiones` (slugs del cubo) y la devuelve como base temporal.
pub async fn extraer_base(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimensiones: &[String],
    indicadores: &[&str],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<Extraccion, String> {
    let referencias: Vec<&str> = dimensiones.iter().map(String::as_str).collect();
    let mut paso = crate::traza::paso("Extracción ancha de Artus (una lectura con todas las dimensiones)");
    paso.detalle(format!("{} dimensiones, periodo {desde} → {hasta}", dimensiones.len()));
    let lectura = leer_completa_repartida(http, direccion_api, token, clave_del_cubo, indicadores, &referencias, desde, hasta).await?;
    paso.detalle(format!("{} dimensiones, periodo {desde} → {hasta}, {} filas", dimensiones.len(), lectura.filas.len()));
    paso.fin();
    Ok(Extraccion {
        clave_del_cubo,
        desde,
        hasta,
        indicadores: indicadores.iter().map(|i| i.to_string()).collect(),
        dimensiones: dimensiones.iter().map(|d| crate::artus::slug_en_cubo(d)).collect(),
        filas: lectura.filas,
        completa: lectura.completa,
    })
}

/// Lectura completa del periodo para la base temporal. Si Artus la corta, reparte por servidor y, si un servidor
/// también se corta, por día. Las consultas de cada reparto van en paralelo (hasta [`SIMULTANEAS`]) y el orden de las
/// filas se conserva.
///
/// A diferencia de [`leer_completa_multi`], no tiene tope de peticiones. Ese tope (12) hacía fallar la base en cuanto
/// había más de 10 servidores o un servidor pasaba de 5000 filas: cada criterio volvía a leer Artus por su cuenta, que
/// era la ruta lenta.
#[allow(clippy::too_many_arguments)]
async fn leer_completa_repartida(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    indicadores: &[&str],
    dimensiones: &[&str],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<Lectura, String> {
    let consulta = Consulta {
        http,
        direccion: format!("{}/query.php", direccion_api.trim_end_matches('/')),
        token,
        clave_del_cubo,
        indicadores: indicadores.to_vec(),
    };

    let completo = consulta.leer(dimensiones, &[], desde, hasta).await?;
    if completo.exacta {
        return Ok(Lectura { filas: completo.filas, completa: true });
    }

    // Artus lo cortó: los servidores con datos en el periodo salen de una consulta de una sola dimensión.
    let servidores = consulta.leer(&dimensiones[..1], &[], desde, hasta).await?;
    let mut completa = servidores.exacta;
    let nombres: Vec<String> = servidores.filas.iter().filter_map(|fila| fila.valores.first().cloned().flatten()).collect();

    let partes: Vec<Result<(Vec<Fila>, bool), String>> = stream::iter(
        nombres.iter().map(|nombre| leer_servidor_repartido(&consulta, dimensiones, nombre, desde, hasta)),
    )
    .buffered(SIMULTANEAS)
    .collect()
    .await;

    let mut filas = Vec::new();
    for parte in partes {
        match parte {
            Ok((del_servidor, exacto)) => {
                if !exacto {
                    completa = false;
                }
                filas.extend(del_servidor);
            }
            // Una falla puntual no tumba la base: ese servidor queda incompleto y se avisa.
            Err(_) => completa = false,
        }
    }
    Ok(Lectura { filas, completa })
}

/// Un servidor de [`leer_completa_repartida`]: su periodo entero; si Artus lo corta, cada día en paralelo.
/// Devuelve sus filas y si quedaron completas.
async fn leer_servidor_repartido(
    consulta: &Consulta<'_>,
    dimensiones: &[&str],
    servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<Fila>, bool), String> {
    let filtro = vec![filtro_de_servidor(dimensiones[0], servidor)];
    let completo = consulta.leer(dimensiones, &filtro, desde, hasta).await?;
    if completo.exacta {
        return Ok((completo.filas, true));
    }

    let usadas = AtomicUsize::new(0);
    leer_partido(consulta, dimensiones, &filtro, desde, hasta, &usadas, usize::MAX).await
}

/// Reparte por la mitad el periodo de una lectura que Artus ya cortó: pide cada mitad y solo sigue partiendo la que
/// vuelve a salir cortada. Un periodo sin filas o con menos de 5000 sale en una petición; solo un día que por sí solo
/// pasa de 5000 filas queda incompleto. Devuelve las filas en orden cronológico y si quedaron completas.
/// `usadas` cuenta las peticiones; al pasar de `maximo` se abandona con error.
fn leer_partido<'a>(
    consulta: &'a Consulta<'a>,
    dimensiones: &'a [&'a str],
    filtros: &'a [Value],
    desde: NaiveDate,
    hasta: NaiveDate,
    usadas: &'a AtomicUsize,
    maximo: usize,
) -> Pin<Box<dyn Future<Output = Result<(Vec<Fila>, bool), String>> + 'a>> {
    Box::pin(async move {
        if desde >= hasta {
            return Ok((Vec::new(), false));
        }
        let medio = desde + Days::new(((hasta - desde).num_days() / 2) as u64);
        let siguiente = medio.succ_opt().ok_or("fecha fuera de rango")?;
        let mitad = |inicio: NaiveDate, fin: NaiveDate| async move {
            if usadas.fetch_add(1, Ordering::Relaxed) >= maximo {
                return Err(format!(
                    "la lectura de {} dimensiones no cabe en {maximo} peticiones: Artus la corta en 5000 filas",
                    dimensiones.len()
                ));
            }
            match consulta.leer(dimensiones, filtros, inicio, fin).await {
                Ok(pagina) if pagina.exacta => Ok((pagina.filas, true)),
                // Cortada con un solo día: no hay más por partir; se conservan sus filas y queda incompleto.
                Ok(pagina) if inicio >= fin => Ok((pagina.filas, false)),
                Ok(_) => leer_partido(consulta, dimensiones, filtros, inicio, fin, usadas, maximo).await,
                Err(error) if error.starts_with("la lectura de ") => Err(error),
                Err(_) => Ok((Vec::new(), false)),
            }
        };
        let (izquierda, derecha) = join(mitad(desde, medio), mitad(siguiente, hasta)).await;
        let (mut filas, exacta_izquierda) = izquierda?;
        let (de_la_derecha, exacta_derecha) = derecha?;
        filas.extend(de_la_derecha);
        Ok((filas, exacta_izquierda && exacta_derecha))
    })
}

/// Guarda la extracción en una tabla del archivo SQLite de `ruta` (el almacén temporal) y la deja activa: desde aquí
/// los criterios se resuelven con consultas a esa tabla, sin volver a Artus.
pub fn activar_base(extraccion: Extraccion, ruta: &Path) -> Result<usize, String> {
    let mut paso = crate::traza::paso("Base temporal (SQLite): crear tabla e insertar la extracción");
    paso.detalle(format!("{} filas × {} dimensiones", extraccion.filas.len(), extraccion.dimensiones.len()));
    let base = BaseAncha::crear(
        ruta,
        extraccion.clave_del_cubo,
        &extraccion.dimensiones,
        &extraccion.indicadores,
        extraccion.desde,
        extraccion.hasta,
        &extraccion.filas,
        extraccion.completa,
    )?;
    let filas = base.filas;
    if let Ok(mut activa) = BASE_TEMPORAL.lock() {
        *activa = Some(base);
    }
    Ok(filas)
}

/// Quita la base temporal. Se llama al empezar cada cliente, para no usar datos de otro.
pub fn desactivar_base() {
    if let Ok(mut base) = BASE_TEMPORAL.lock() {
        *base = None;
    }
}

/// Lee `dimensiones` entre `desde` y `hasta`. Si la base temporal cubre ese periodo y esas dimensiones, la lectura
/// sale de ella (sin consultar Artus); si no, se consulta a Artus como antes.
pub async fn leer_completa(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimensiones: &[&str],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<Lectura, String> {
    if let Some(lectura) = leer_desde_base(clave_del_cubo, dimensiones, INDICADOR_DE_UNIDADES, &[], desde, hasta) {
        return Ok(lectura);
    }
    leer_completa_en_red(http, direccion_api, token, clave_del_cubo, dimensiones, desde, hasta).await
}

/// Lo que la base ancha activa resuelve para `dimensiones` sumando `indicador` (sin filtros); `None` si no la cubre.
pub fn leer_de_la_base(
    clave_del_cubo: i64,
    dimensiones: &[&str],
    indicador: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Option<Lectura> {
    leer_desde_base(clave_del_cubo, dimensiones, indicador, &[], desde, hasta)
}

/// Proyecta la base temporal a `dimensiones` (en ese orden), sumando las unidades de cada grupo. `None` si la base
/// no cubre el periodo o si falta alguna dimensión.
fn leer_desde_base(
    clave_del_cubo: i64,
    dimensiones: &[&str],
    indicador: &str,
    filtros: &[Value],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Option<Lectura> {
    let t = std::time::Instant::now();
    let lectura = leer_desde_base_sin_traza(clave_del_cubo, dimensiones, indicador, filtros, desde, hasta)?;
    crate::traza::consulta_a_base(dimensiones, lectura.filas.len(), t.elapsed());
    Some(lectura)
}

fn leer_desde_base_sin_traza(
    clave_del_cubo: i64,
    dimensiones: &[&str],
    indicador: &str,
    filtros: &[Value],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Option<Lectura> {
    let activa = BASE_TEMPORAL.lock().ok()?;
    let base = activa.as_ref()?;
    if base.clave_del_cubo != clave_del_cubo || base.desde != desde || base.hasta != hasta {
        return None;
    }
    let slugs: Vec<String> = dimensiones.iter().map(|d| crate::artus::slug_en_cubo(d)).collect();
    // Los filtros fijos de una vista (por ejemplo, un subtipo de venta) se aplican aquí con un WHERE.
    let mut condiciones: Vec<(String, Vec<String>)> = Vec::new();
    for filtro in filtros {
        let dimension = crate::artus::slug_en_cubo(filtro.get("dimension")?.as_str()?);
        let valores: Vec<String> =
            filtro.get("values")?.as_array()?.iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
        condiciones.push((dimension, valores));
    }
    let filas = base.proyectar(&slugs, indicador, &condiciones)?;
    Some(Lectura { filas, completa: base.completa })
}

/// Lee `dimensiones` entre `desde` y `hasta`. La primera dimensión debe ser la de
/// servidor: es la que se usa para repartir la lectura cuando Artus la corta.
pub async fn leer_completa_en_red(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimensiones: &[&str],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<Lectura, String> {
    leer_completa_multi(http, direccion_api, token, clave_del_cubo, &[INDICADOR_DE_UNIDADES], &[], dimensiones, desde, hasta).await
}

/// Igual que [`leer_completa_en_red`] pero sobre el indicador que se indique (sí sale de la base temporal si esta cubre el periodo, las dimensiones y el indicador).
#[allow(clippy::too_many_arguments)]
pub async fn leer_completa_con_indicador(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    indicador: &str,
    dimensiones: &[&str],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<Lectura, String> {
    leer_completa_filtrada(http, direccion_api, token, clave_del_cubo, indicador, &[], dimensiones, desde, hasta).await
}

/// Igual que [`leer_completa_con_indicador`] pero con filtros fijos en todas las consultas (por ejemplo, un subtipo de venta).
#[allow(clippy::too_many_arguments)]
pub async fn leer_completa_filtrada(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    indicador: &str,
    filtros_base: &[Value],
    dimensiones: &[&str],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<Lectura, String> {
    if let Some(lectura) = leer_desde_base(clave_del_cubo, dimensiones, indicador, filtros_base, desde, hasta) {
        return Ok(lectura);
    }
    leer_completa_multi(http, direccion_api, token, clave_del_cubo, &[indicador], filtros_base, dimensiones, desde, hasta).await
}

/// Igual que [`leer_completa_con_indicador`], usando los servidores ya conocidos para repartir una lectura cortada
/// sin gastar una petición en enumerarlos.
#[allow(clippy::too_many_arguments)]
pub async fn leer_completa_con_indicador_y_servidores(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    indicador: &str,
    dimensiones: &[&str],
    desde: NaiveDate,
    hasta: NaiveDate,
    servidores: &[String],
) -> Result<Lectura, String> {
    leer_completa_multi_con_servidores(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        &[indicador],
        &[],
        dimensiones,
        desde,
        hasta,
        Some(servidores),
    )
    .await
}

/// La lectura de red con todos los indicadores que se pidan a la vez: el primero va en `unidades` y los demás en `mas`.
/// Reparte por servidor y por día cuando Artus corta la consulta.
#[allow(clippy::too_many_arguments)]
pub async fn leer_completa_multi(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    indicadores: &[&str],
    filtros_base: &[Value],
    dimensiones: &[&str],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<Lectura, String> {
    leer_completa_multi_con_servidores(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        indicadores,
        filtros_base,
        dimensiones,
        desde,
        hasta,
        None,
    )
    .await
}

/// Igual que [`leer_completa_multi`], pero con los servidores ya conocidos: si Artus corta la consulta, se pide
/// directamente el detalle de cada servidor sin la petición que enumera los servidores.
#[allow(clippy::too_many_arguments)]
pub async fn leer_completa_multi_con_servidores(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    indicadores: &[&str],
    filtros_base: &[Value],
    dimensiones: &[&str],
    desde: NaiveDate,
    hasta: NaiveDate,
    servidores_conocidos: Option<&[String]>,
) -> Result<Lectura, String> {
    let consulta = Consulta {
        http,
        direccion: format!("{}/query.php", direccion_api.trim_end_matches('/')),
        token,
        clave_del_cubo,
        indicadores: indicadores.to_vec(),
    };

    // 1. El periodo completo.
    let completo = consulta.leer(dimensiones, filtros_base, desde, hasta).await?;
    if completo.exacta {
        return Ok(Lectura {
            filas: completo.filas,
            completa: true,
        });
    }

    // 2. Artus lo cortó: se reparte por servidor (de la lista conocida o enumerándolos).
    let mut peticiones = 1usize; // la lectura completa cortada
    let mut completa = true;
    let nombres: BTreeSet<String> = match servidores_conocidos {
        Some(lista) => lista.iter().cloned().collect(),
        None => {
            let servidores = consulta.leer(&dimensiones[..1], filtros_base, desde, hasta).await?;
            peticiones += 1;
            completa = servidores.exacta;
            servidores
                .filas
                .iter()
                .filter_map(|fila| fila.valores.first().cloned().flatten())
                .collect()
        }
    };
    let usadas = AtomicUsize::new(peticiones);
    let mut filas = Vec::new();
    for nombre in nombres {
        if usadas.fetch_add(1, Ordering::Relaxed) >= MAXIMO_AL_REPARTIR {
            return Err(format!(
                "la lectura de {} dimensiones no cabe en {MAXIMO_AL_REPARTIR} peticiones: Artus la corta en 5000 filas",
                dimensiones.len()
            ));
        }
        let mut filtro: Vec<Value> = filtros_base.to_vec();
        filtro.push(filtro_de_servidor(dimensiones[0], &nombre));
        match consulta.leer(dimensiones, &filtro, desde, hasta).await {
            Ok(del_servidor) => {
                if del_servidor.exacta {
                    filas.extend(del_servidor.filas);
                    continue;
                }
                // 3. Ese servidor sigue cortado: se parte su periodo por la mitad hasta que cada pedazo quepa.
                let (partes, exacta) =
                    leer_partido(&consulta, dimensiones, &filtro, desde, hasta, &usadas, MAXIMO_AL_REPARTIR).await.map_err(
                        |error| format!("{error} (el servidor «{nombre}» la pasa de 5000 filas)"),
                    )?;
                if !exacta {
                    completa = false;
                }
                filas.extend(partes);
            }
            // Un nombre que el filtro rechaza o una falla puntual: se marca incompleto.
            Err(_) => completa = false,
        }
    }

    Ok(Lectura { filas, completa })
}

/// Una sola consulta con los filtros ya armados (por ejemplo, una clave de cliente): sus filas y si Artus la dio
/// exacta. Sirve para consultas que traen pocas filas; no reparte la lectura.
pub async fn leer_filtrada(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimensiones: &[&str],
    filtros: &[Value],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<Lectura, String> {
    leer_filtrada_con_indicador(http, direccion_api, token, clave_del_cubo, INDICADOR_DE_UNIDADES, dimensiones, filtros, desde, hasta).await
}

/// Igual que [`leer_filtrada`] sobre el indicador que se indique.
#[allow(clippy::too_many_arguments)]
pub async fn leer_filtrada_con_indicador(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    indicador: &str,
    dimensiones: &[&str],
    filtros: &[Value],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<Lectura, String> {
    let consulta = Consulta {
        http,
        direccion: format!("{}/query.php", direccion_api.trim_end_matches('/')),
        token,
        clave_del_cubo,
        indicadores: vec![indicador],
    };
    let pagina = consulta.leer(dimensiones, filtros, desde, hasta).await?;
    Ok(Lectura {
        filas: pagina.filas,
        completa: pagina.exacta,
    })
}

/// Filtro estructurado de Artus: la dimensión de servidor igual a ese nombre exacto.
fn filtro_de_servidor(dimension: &str, nombre: &str) -> Value {
    json!({ "dimension": dimension, "values": [nombre], "by": "description" })
}

impl Consulta<'_> {
    /// Una lectura a Artus; si esa misma consulta ya se hizo en esta evaluación, se devuelve la guardada.
    async fn leer(
        &self,
        dimensiones: &[&str],
        filtros: &[Value],
        desde: NaiveDate,
        hasta: NaiveDate,
    ) -> Result<Pagina, String> {
        let clave = format!(
            "{}|{}|{:?}|{:?}|{}|{desde}|{hasta}",
            self.direccion,
            self.clave_del_cubo,
            self.indicadores,
            dimensiones,
            serde_json::to_string(filtros).unwrap_or_default()
        );
        let t = std::time::Instant::now();
        if let Some(pagina) = LECTURAS_HECHAS.lock().ok().and_then(|hechas| hechas.as_ref()?.get(&clave).cloned()) {
            crate::traza::lectura_repetida(dimensiones, desde, hasta, pagina.filas.len(), t.elapsed());
            return Ok(pagina);
        }
        let pagina = self.leer_de_artus(dimensiones, filtros, desde, hasta).await?;
        if let Ok(mut hechas) = LECTURAS_HECHAS.lock() {
            hechas.get_or_insert_with(Default::default).insert(clave, pagina.clone());
        }
        Ok(pagina)
    }

    async fn leer_de_artus(
        &self,
        dimensiones: &[&str],
        filtros: &[Value],
        desde: NaiveDate,
        hasta: NaiveDate,
    ) -> Result<Pagina, String> {
        let inicio = formato_iso(desde);
        let fin = formato_iso(hasta);
        // Cada cubo nombra algunas dimensiones distinto (p. ej. «compania» o «nuevo-usado»): se usa el nombre del cubo.
        let nombres_en_cubo: Vec<String> = dimensiones.iter().map(|d| crate::artus::slug_en_cubo(d)).collect();
        let dimensiones: Vec<&str> = nombres_en_cubo.iter().map(String::as_str).collect();
        let mut filas = Vec::new();
        let mut pagina = 1u32;
        let mut exacta = true;

        loop {
            let mut cuerpo = json!({
                "cubeKey": self.clave_del_cubo,
                "dimensions": dimensiones,
                "indicators": self.indicadores,
                "period": { "key": PERIODO_DIA, "start": inicio, "end": fin },
                "pageSize": TAMANO_DE_PAGINA,
                "currentPage": pagina,
            });
            if !filtros.is_empty() {
                cuerpo["filters"] = json!(filtros);
            }
            let carga = self.pedir(&cuerpo).await?;

            let columnas: Vec<&str> = carga
                .pointer("/payload/columns")
                .and_then(Value::as_array)
                .map(|cols| cols.iter().filter_map(|c| c.get("slug").and_then(Value::as_str)).collect())
                .unwrap_or_default();
            let posicion = |nombre: &str| {
                columnas
                    .iter()
                    .position(|c| *c == nombre)
                    .ok_or_else(|| format!("la respuesta no trae la columna «{nombre}»"))
            };
            let posiciones: Vec<usize> = dimensiones.iter().map(|d| posicion(d)).collect::<Result<_, _>>()?;
            let pos_indicadores: Vec<usize> =
                self.indicadores.iter().map(|i| posicion(i)).collect::<Result<_, _>>()?;

            for fila in carga.pointer("/payload/rows").and_then(Value::as_array).into_iter().flatten() {
                filas.push(Fila {
                    valores: posiciones.iter().map(|&p| valor_de(fila.get(p))).collect(),
                    unidades: unidades_de(fila.get(pos_indicadores[0])),
                    mas: pos_indicadores[1..].iter().map(|&p| unidades_de(fila.get(p))).collect(),
                });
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
            // Si Artus corta la consulta en su tope, el resultado no sirve como lectura exacta y quien llamó la
            // repartirá; se corta aquí para no gastar otras cuatro páginas que se iban a descartar.
            if !es_exacto {
                exacta = false;
                break;
            }
            if total_de_paginas > MAXIMO_DE_PAGINAS {
                exacta = false;
            }
            if pagina >= total_de_paginas || pagina >= MAXIMO_DE_PAGINAS {
                break;
            }
            pagina += 1;
        }

        Ok(Pagina { filas, exacta })
    }

    /// POST con pausa y reintentos ante 429 (demasiadas peticiones).
    async fn pedir(&self, cuerpo: &Value) -> Result<Value, String> {
        for intento in 1..=REINTENTOS {
            let espera = crate::red::pausa().await;
            let t_respuesta = std::time::Instant::now();
            let respuesta = match self
                .http
                .post(&self.direccion)
                .bearer_auth(self.token)
                .header(ACCEPT, "application/json")
                .json(cuerpo)
                .send()
                .await
            {
                Ok(respuesta) => respuesta,
                Err(error) => {
                    crate::traza::peticion(cuerpo, intento, 0, None, espera, t_respuesta.elapsed());
                    // Corte de red o tiempo agotado: se reintenta unas veces antes de rendirse.
                    if intento < REINTENTOS_DE_RED {
                        tokio::time::sleep(std::time::Duration::from_secs(u64::from(2 * intento))).await;
                        continue;
                    }
                    return Err(format!("error de red en la consulta: {error}"));
                }
            };

            let estado = respuesta.status();
            if estado == StatusCode::TOO_MANY_REQUESTS && intento < REINTENTOS {
                crate::traza::peticion(cuerpo, intento, estado.as_u16(), None, espera, t_respuesta.elapsed());
                crate::red::esperar_por_429(intento).await;
                continue;
            }
            if !estado.is_success() {
                let texto = respuesta.text().await.unwrap_or_default();
                crate::traza::peticion(cuerpo, intento, estado.as_u16(), None, espera, t_respuesta.elapsed());
                return Err(format!("consulta {estado}: {}", recortar(&texto)));
            }
            let carga = respuesta
                .json::<Value>()
                .await
                .map_err(|error| format!("respuesta de la consulta con formato inválido: {error}"));
            crate::traza::peticion(cuerpo, intento, estado.as_u16(), carga.as_ref().ok(), espera, t_respuesta.elapsed());
            return carga;
        }
        Err("la consulta siguió recibiendo 429 tras los reintentos".to_string())
    }
}

/// Valor de una celda: nulo o vacío es `None`; un número llega como texto.
pub fn valor_de(valor: Option<&Value>) -> Option<String> {
    match valor? {
        Value::Null => None,
        Value::String(texto) => {
            let limpio = texto.trim();
            if limpio.is_empty() { None } else { Some(limpio.to_string()) }
        }
        otro => Some(otro.to_string()),
    }
}

/// Unidades: número o texto numérico; nulo o ilegible cuenta como 0.
fn unidades_de(valor: Option<&Value>) -> f64 {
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
    fn la_base_temporal_suma_las_unidades_al_proyectar_y_no_resuelve_lo_que_no_cubre() {
        let mes = NaiveDate::from_ymd_opt(2026, 12, 1).expect("fecha");
        let hoy = NaiveDate::from_ymd_opt(2026, 12, 14).expect("fecha");
        let ruta = std::env::temp_dir().join(format!("prueba_base_ancha_{}.sqlite", std::process::id()));
        let fila = |srv: &str, vin: &str, a: f64, b: f64| Fila {
            valores: vec![Some(srv.to_string()), Some(vin.to_string())],
            unidades: a,
            mas: vec![b],
        };
        activar_base(
            Extraccion {
                clave_del_cubo: 7,
                desde: mes,
                hasta: hoy,
                indicadores: vec!["uds".to_string(), "venta".to_string()],
                dimensiones: vec!["servidor".to_string(), "vin".to_string()],
                filas: vec![fila("A", "v1", 1.0, 10.0), fila("A", "v1", -1.0, 5.0), fila("A", "v2", 2.0, 1.0)],
                completa: true,
            },
            &ruta,
        )
        .expect("se guarda en SQLite");
        // Proyectar a servidor suma los grupos de cada VIN: +1 −1 +2 => 2 para A; el otro indicador, 16.
        let lectura = leer_desde_base(7, &["servidor"], "uds", &[], mes, hoy).expect("la base cubre el periodo");
        assert_eq!(lectura.filas.len(), 1);
        assert_eq!(lectura.filas[0].unidades, 2.0);
        assert!(lectura.completa);
        let venta = leer_desde_base(7, &["servidor"], "venta", &[], mes, hoy).expect("segundo indicador");
        assert_eq!(venta.filas[0].unidades, 16.0);
        // Un filtro fijo se aplica con WHERE.
        let filtro = [json!({ "dimension": "vin", "values": ["V2"], "by": "key" })];
        let filtrada = leer_desde_base(7, &["servidor"], "uds", &filtro, mes, hoy).expect("filtrada");
        assert_eq!(filtrada.filas[0].unidades, 2.0);
        // Otro periodo, otro cubo, una dimensión o un indicador que la base no trae, no se resuelven desde aquí.
        assert!(leer_desde_base(7, &["servidor"], "uds", &[], mes, mes).is_none());
        assert!(leer_desde_base(8, &["servidor"], "uds", &[], mes, hoy).is_none());
        assert!(leer_desde_base(7, &["clientes"], "uds", &[], mes, hoy).is_none());
        assert!(leer_desde_base(7, &["servidor"], "otro", &[], mes, hoy).is_none());
        desactivar_base();
        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn el_filtro_de_servidor_usa_la_descripcion_exacta() {
        let filtro = filtro_de_servidor("servidor", "BMW Interlomas");
        assert_eq!(filtro["dimension"], "servidor");
        assert_eq!(filtro["values"][0], "BMW Interlomas");
        assert_eq!(filtro["by"], "description");
    }

    #[test]
    fn un_valor_nulo_o_vacio_no_cuenta_como_texto() {
        assert_eq!(valor_de(Some(&Value::Null)), None);
        assert_eq!(valor_de(Some(&Value::from("   "))), None);
        assert_eq!(valor_de(Some(&Value::from(" BMW "))), Some("BMW".to_string()));
        assert_eq!(valor_de(Some(&Value::from(7))), Some("7".to_string()));
        assert_eq!(valor_de(None), None);
    }

    /// Validación contra Artus, solo lectura: la lectura de 9 dimensiones (que Artus
    /// corta en 5000 filas) debe salir completa, y sus valores deben coincidir con los
    /// de la lectura exacta de 6 dimensiones. Se corre a mano:
    /// `cargo test validar_lectura_completa -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn validar_lectura_completa_contra_artus() {
        use std::collections::BTreeSet;

        dotenvy::dotenv().ok();
        let cliente = crate::auth::credenciales_desde_el_entorno()
            .into_iter()
            .find(|c| c.identificador == "CONTINENTAL")
            .expect("CONTINENTAL en el .env");
        let http = Client::builder().build().expect("cliente http");
        let token = cliente.iniciar_sesion(&http).await.expect("token");
        let esquema = crate::artus::esquema_venta_autos(&http, &cliente.direccion_api, &token)
            .await
            .expect("esquema")
            .expect("cubo Venta Autos");
        let servidor = esquema.dimension_de_servidor().expect("dimensión de servidor").to_string();
        let hoy = crate::calendario::hoy_en_mexico();
        let desde = crate::venta_autos::homologacion::datos::primer_dia_del_mes(hoy);

        let seis = [servidor.as_str(), "companias", "sucursal", "tipo-de-vehiculo", "version", "tipo-de-venta", "marca-sucursal"];
        let nueve = [
            servidor.as_str(),
            "companias",
            "sucursal",
            "clientes",
            "tipo-de-vehiculo",
            "version",
            "nuevousado",
            "marca-sucursal",
            "tipo-de-venta",
        ];

        let antes = crate::red::peticiones();
        let de_seis = leer_completa(&http, &cliente.direccion_api, &token, esquema.clave, &seis, desde, hoy)
            .await
            .expect("6 dimensiones");
        let tras_seis = crate::red::peticiones();
        let de_nueve = leer_completa(&http, &cliente.direccion_api, &token, esquema.clave, &nueve, desde, hoy)
            .await
            .expect("9 dimensiones");
        let tras_nueve = crate::red::peticiones();

        println!("6 dimensiones: {} filas, completa={}, {} peticiones", de_seis.filas.len(), de_seis.completa, tras_seis - antes);
        println!("9 dimensiones: {} filas, completa={}, {} peticiones", de_nueve.filas.len(), de_nueve.completa, tras_nueve - tras_seis);

        // Valores por servidor y dimensión compartida (posiciones de `seis` dentro de `nueve`).
        let posiciones_en_nueve = [0usize, 1, 2, 4, 5, 8, 7];
        let mut desiguales = 0usize;
        for (i, &p) in posiciones_en_nueve.iter().enumerate().skip(1) {
            let a: BTreeSet<(Option<String>, Option<String>)> =
                de_seis.filas.iter().map(|f| (f.valores[0].clone(), f.valores[i].clone())).collect();
            let b: BTreeSet<(Option<String>, Option<String>)> =
                de_nueve.filas.iter().map(|f| (f.valores[0].clone(), f.valores[p].clone())).collect();
            if a != b {
                desiguales += 1;
                println!("  dimensión {} difiere: {} contra {} pares servidor-valor", seis[i], a.len(), b.len());
            }
        }
        println!("dimensiones con diferencias: {desiguales} de 6");
        assert!(de_nueve.completa, "la lectura de 9 dimensiones debería salir completa");
        assert_eq!(desiguales, 0, "las dimensiones compartidas deben coincidir");
    }

    #[test]
    fn las_unidades_se_leen_como_numero_o_texto() {
        assert_eq!(unidades_de(Some(&Value::from(2))), 2.0);
        assert_eq!(unidades_de(Some(&Value::from("1.5"))), 1.5);
        assert_eq!(unidades_de(Some(&Value::Null)), 0.0);
        assert_eq!(unidades_de(None), 0.0);
    }
}
