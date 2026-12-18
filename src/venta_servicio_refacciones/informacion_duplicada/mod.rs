//! Criterio de información duplicada del cubo «Venta Servicio y Refacciones».
//!
//! Sobre el indicador Cantidad Ordenes Reparacion Facturadas, agrupado por compañía, sucursal, folio de orden
//! y folio de factura. La suma de cada grupo no debe ser mayor a 1: si lo es, el grupo está duplicado.
//! Las filas sin folio de orden o sin folio de factura no se pueden agrupar y no entran al cálculo. Un folio «NA»
//! sí se agrupa como cualquier otro.
//!
//! Cuando un grupo está duplicado, el detalle del servidor (`nota`) dice la compañía, la sucursal y los folios.
//!
//! Calificación en tres niveles:
//! - Servidor, todo o nada: 10 si ningún grupo está duplicado; 5 si alguno lo está.
//! - DMS: promedio de sus servidores.
//! - Cubo: promedio de sus DMS.
//!
//! La regla es pura: recibe las filas ya leídas (ver [`filas`]).

use std::collections::BTreeMap;

use chrono::NaiveDate;
use reqwest::Client;
use serde::{Deserialize, Serialize};

use futures_util::stream::{self, StreamExt};

use crate::lectura::{Fila, SIMULTANEAS, leer_filtrada_con_indicador};
use serde_json::json;

/// Calificación máxima del criterio.
pub const CALIFICACION_MAXIMA: f64 = 10.0;
/// Calificación de un servidor con al menos un grupo duplicado.
pub const CALIFICACION_CON_FALLA: f64 = 5.0;
/// Suma máxima del indicador por grupo.
pub const MAXIMO_POR_GRUPO: f64 = 1.0;
/// Indicador sobre el que se mide.
pub const INDICADOR: &str = "cantidad-ordenes-reparacion-facturadas";
/// Dimensiones que se piden después del servidor: compañía, sucursal, folio de orden y folio de factura.
pub const DIMENSIONES: [&str; 4] = ["companias", "sucursal", "folio-orden-reparacion", "folio-factura"];

const SIN_SERVIDOR: &str = "(sin servidor)";
const SIN_DMS: &str = "(sin DMS)";
const SIN_DATO: &str = "(sin dato)";
/// Cuántos grupos duplicados se citan en la nota de un servidor.
const EJEMPLOS: usize = 10;

/// Una fila de la consulta.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilaDeOrdenes {
    pub servidor: Option<String>,
    pub compania: Option<String>,
    pub sucursal: Option<String>,
    pub folio_orden: Option<String>,
    pub folio_factura: Option<String>,
    pub ordenes: f64,
}

/// Un grupo (compañía, sucursal, folio de orden, folio de factura) con más de una orden facturada.
#[derive(Debug, Clone, Serialize)]
pub struct OrdenDuplicada {
    pub compania: String,
    pub sucursal: String,
    pub folio_orden: String,
    pub folio_factura: String,
    pub ordenes: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ServidorDuplicado {
    pub servidor: String,
    pub calificacion: f64,
    pub grupos_evaluados: usize,
    /// Filas que entran al cálculo (con folio de orden y de factura).
    pub filas_evaluadas: i64,
    pub duplicados: Vec<OrdenDuplicada>,
    pub nota: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DmsDuplicado {
    pub dms: String,
    pub calificacion: f64,
    pub servidores: Vec<ServidorDuplicado>,
}

#[derive(Debug, Clone)]
pub struct Veredicto {
    pub calificacion: f64,
    pub dms: Vec<DmsDuplicado>,
    pub motivo: String,
}

/// Lee el indicador por servidor, compañía, sucursal, folio de orden y folio de factura entre `desde` y `hasta`,
/// y si la lectura quedó completa. Enumera primero los servidores con datos en el periodo.
#[allow(dead_code)]
pub async fn filas(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<FilaDeOrdenes>, bool), String> {
    let de_servidores = leer_filtrada_con_indicador(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        INDICADOR,
        &[dimension_de_servidor],
        &[],
        desde,
        hasta,
    )
    .await?;
    let servidores: Vec<String> = de_servidores
        .filas
        .iter()
        .filter_map(|fila| fila.valores.first().cloned().flatten())
        .collect();
    let (filas, completa) = filas_de_servidores(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        desde,
        hasta,
        &servidores,
    )
    .await?;
    Ok((filas, de_servidores.completa && completa))
}

/// Lee el indicador con los servidores ya conocidos: se pide servidor por servidor y, si uno pasa el tope de 5000
/// filas, se parte por sucursal (que forma parte de la llave del grupo) en vez de por día. Repartir por día
/// multiplicaba las peticiones y hacía fallar el criterio en servidores grandes como Autopolis VW.
#[allow(clippy::too_many_arguments)]
pub async fn filas_de_servidores(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
    servidores: &[String],
) -> Result<(Vec<FilaDeOrdenes>, bool), String> {
    let mut dimensiones: Vec<&str> = vec![dimension_de_servidor];
    dimensiones.extend(DIMENSIONES);

    // Cada servidor es una lectura aparte: se piden en paralelo y las filas salen en el orden de `servidores`.
    let partes: Vec<(Vec<FilaDeOrdenes>, bool)> = stream::iter(servidores.iter().map(|servidor| {
        filas_de_un_servidor(http, direccion_api, token, clave_del_cubo, dimension_de_servidor, &dimensiones, servidor, desde, hasta)
    }))
    .buffered(SIMULTANEAS)
    .collect()
    .await;

    let mut resultado = Vec::new();
    let mut completa = true;
    for (filas, ok) in partes {
        resultado.extend(filas);
        if !ok {
            completa = false;
        }
    }
    Ok((resultado, completa))
}

/// Las filas de un servidor (ver [`filas_de_servidores`]). Si el servidor pasa de 5000 filas, se parte por sucursal.
/// Devuelve sus filas y si quedaron completas.
#[allow(clippy::too_many_arguments)]
async fn filas_de_un_servidor(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    dimensiones: &[&str],
    servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> (Vec<FilaDeOrdenes>, bool) {
    let filtro_servidor = json!({ "dimension": dimension_de_servidor, "values": [servidor], "by": "description" });
    let del_servidor = leer_filtrada_con_indicador(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        INDICADOR,
        dimensiones,
        &[filtro_servidor.clone()],
        desde,
        hasta,
    )
    .await;
    let del_servidor = match del_servidor {
        Ok(lectura) if lectura.completa => return (a_filas(lectura.filas), true),
        Ok(lectura) => lectura,
        Err(_) => return (Vec::new(), false),
    };

    // El servidor pasa de 5000 filas: se parte por sucursal.
    let mut completa = true;
    let de_sucursales = leer_filtrada_con_indicador(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        INDICADOR,
        &[dimension_de_servidor, "sucursal"],
        &[filtro_servidor.clone()],
        desde,
        hasta,
    )
    .await;
    let mut sucursales: Vec<String> = Vec::new();
    match &de_sucursales {
        Ok(lectura) => {
            if !lectura.completa {
                completa = false;
            }
            for fila in &lectura.filas {
                if let Some(sucursal) = fila.valores.get(1).cloned().flatten() {
                    if !sucursales.contains(&sucursal) {
                        sucursales.push(sucursal);
                    }
                }
            }
        }
        Err(_) => completa = false,
    }
    if sucursales.is_empty() {
        return (a_filas(del_servidor.filas), false);
    }

    let mut resultado = Vec::new();
    for sucursal in sucursales {
        let filtro_sucursal = json!({ "dimension": "sucursal", "values": [sucursal], "by": "description" });
        let filtros = [filtro_servidor.clone(), filtro_sucursal];
        match leer_filtrada_con_indicador(http, direccion_api, token, clave_del_cubo, INDICADOR, dimensiones, &filtros, desde, hasta).await {
            Ok(lectura) => {
                if !lectura.completa {
                    completa = false;
                }
                resultado.extend(a_filas(lectura.filas));
            }
            Err(_) => completa = false,
        }
    }
    (resultado, completa)
}

fn a_filas(filas: Vec<Fila>) -> Vec<FilaDeOrdenes> {
    filas
        .into_iter()
        .map(|fila| FilaDeOrdenes {
            servidor: fila.valores.first().cloned().flatten(),
            compania: fila.valores.get(1).cloned().flatten(),
            sucursal: fila.valores.get(2).cloned().flatten(),
            folio_orden: fila.valores.get(3).cloned().flatten(),
            folio_factura: fila.valores.get(4).cloned().flatten(),
            ordenes: fila.unidades,
        })
        .collect()
}

/// Califica información duplicada por servidor, DMS y cubo.
pub fn duplicados(filas: &[FilaDeOrdenes], dms_de: &BTreeMap<String, String>) -> Veredicto {
    type Clave = (String, String, String, String);
    let mut por_servidor: BTreeMap<String, (BTreeMap<Clave, f64>, i64)> = BTreeMap::new();
    for fila in filas {
        let (Some(orden), Some(factura)) = (limpio(&fila.folio_orden), limpio(&fila.folio_factura)) else {
            continue;
        };
        let servidor = fila.servidor.clone().unwrap_or_else(|| SIN_SERVIDOR.to_string());
        let compania = limpio(&fila.compania).unwrap_or_else(|| SIN_DATO.to_string());
        let sucursal = limpio(&fila.sucursal).unwrap_or_else(|| SIN_DATO.to_string());
        let (grupos, evaluadas) = por_servidor.entry(servidor).or_default();
        *evaluadas += 1;
        *grupos.entry((compania, sucursal, orden, factura)).or_insert(0.0) += fila.ordenes;
    }

    let mut por_dms: BTreeMap<String, Vec<ServidorDuplicado>> = BTreeMap::new();
    for (servidor, (grupos, filas_evaluadas)) in por_servidor {
        let grupos_evaluados = grupos.len();
        let duplicados: Vec<OrdenDuplicada> = grupos
            .into_iter()
            .filter(|(_, suma)| *suma > MAXIMO_POR_GRUPO + 1e-9)
            .map(|((compania, sucursal, folio_orden, folio_factura), suma)| OrdenDuplicada {
                compania,
                sucursal,
                folio_orden,
                folio_factura,
                ordenes: suma,
            })
            .collect();
        let calificacion = if duplicados.is_empty() { CALIFICACION_MAXIMA } else { CALIFICACION_CON_FALLA };
        let nota = nota_del_servidor(&servidor, calificacion, grupos_evaluados, &duplicados);
        let dms = dms_de.get(&servidor).cloned().unwrap_or_else(|| SIN_DMS.to_string());
        por_dms.entry(dms).or_default().push(ServidorDuplicado {
            servidor,
            calificacion,
            grupos_evaluados,
            filas_evaluadas,
            duplicados,
            nota,
        });
    }

    let dms: Vec<DmsDuplicado> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let notas: Vec<f64> = servidores.iter().map(|s| s.calificacion).collect();
            DmsDuplicado { dms: nombre, calificacion: promedio(&notas), servidores }
        })
        .collect();
    if dms.is_empty() {
        return Veredicto {
            calificacion: 0.0,
            dms,
            motivo: "Sin órdenes de reparación facturadas con folio en el periodo.".to_string(),
        };
    }
    let notas: Vec<f64> = dms.iter().map(|d| d.calificacion).collect();
    let calificacion = promedio(&notas);
    let grupos: usize = dms.iter().flat_map(|d| &d.servidores).map(|s| s.grupos_evaluados).sum();
    let repetidos: usize = dms.iter().flat_map(|d| &d.servidores).map(|s| s.duplicados.len()).sum();
    let motivo = format!(
        "{repetidos} de {grupos} grupos compañía-sucursal-folio orden-folio factura tienen más de {MAXIMO_POR_GRUPO:.0} orden facturada."
    );
    Veredicto { calificacion, dms, motivo }
}

fn limpio(valor: &Option<String>) -> Option<String> {
    valor.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string)
}

fn nota_del_servidor(servidor: &str, calificacion: f64, grupos: usize, duplicados: &[OrdenDuplicada]) -> String {
    if duplicados.is_empty() {
        return format!("El servidor {servidor} sacó {calificacion:.2}: ninguno de sus {grupos} grupos tiene más de 1 orden facturada.");
    }
    let mut ordenados: Vec<&OrdenDuplicada> = duplicados.iter().collect();
    ordenados.sort_by(|a, b| b.ordenes.partial_cmp(&a.ordenes).unwrap_or(std::cmp::Ordering::Equal));
    let citados: Vec<String> = ordenados
        .iter()
        .take(EJEMPLOS)
        .map(|d| {
            format!(
                "orden {} / factura {} en {} ({}): {}",
                d.folio_orden, d.folio_factura, d.sucursal, d.compania, d.ordenes
            )
        })
        .collect();
    let resto = duplicados.len().saturating_sub(EJEMPLOS);
    let mas = if resto > 0 { format!(" y {resto} más") } else { String::new() };
    format!(
        "El servidor {servidor} sacó {calificacion:.2} porque {} de sus {grupos} grupos tienen más de 1 orden facturada: {}{mas}.",
        duplicados.len(),
        citados.join("; ")
    )
}

fn promedio(valores: &[f64]) -> f64 {
    if valores.is_empty() {
        return 0.0;
    }
    ((valores.iter().sum::<f64>() / valores.len() as f64) * 100.0).round() / 100.0
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn fila(servidor: &str, compania: &str, sucursal: &str, orden: Option<&str>, factura: Option<&str>, n: f64) -> FilaDeOrdenes {
        FilaDeOrdenes {
            servidor: Some(servidor.into()),
            compania: Some(compania.into()),
            sucursal: Some(sucursal.into()),
            folio_orden: orden.map(str::to_string),
            folio_factura: factura.map(str::to_string),
            ordenes: n,
        }
    }

    fn dms(pares: &[(&str, &str)]) -> BTreeMap<String, String> {
        pares.iter().map(|(s, d)| (s.to_string(), d.to_string())).collect()
    }

    #[test]
    fn una_orden_por_grupo_vale_diez() {
        let filas = vec![fila("A", "C", "S", Some("1"), Some("F1"), 1.0), fila("A", "C", "S", Some("2"), Some("F2"), 1.0)];
        let v = duplicados(&filas, &dms(&[("A", "X")]));
        assert_eq!(v.calificacion, 10.0);
        assert_eq!(v.dms[0].servidores[0].grupos_evaluados, 2);
    }

    #[test]
    fn un_grupo_con_mas_de_una_orden_es_duplicado_y_la_nota_dice_cual() {
        let filas = vec![fila("A", "C", "S", Some("77"), Some("F9"), 2.0), fila("A", "C", "S", Some("2"), Some("F2"), 1.0)];
        let v = duplicados(&filas, &dms(&[("A", "X")]));
        let a = &v.dms[0].servidores[0];
        assert_eq!(a.calificacion, 5.0);
        assert_eq!(a.duplicados.len(), 1);
        assert!(a.nota.contains("orden 77 / factura F9 en S (C): 2"), "nota: {}", a.nota);
    }

    #[test]
    fn el_mismo_grupo_en_varias_filas_se_suma() {
        let filas = vec![fila("A", "C", "S", Some("1"), Some("F1"), 1.0), fila("A", "C", "S", Some("1"), Some("F1"), 1.0)];
        assert_eq!(duplicados(&filas, &dms(&[("A", "X")])).calificacion, 5.0);
    }

    #[test]
    fn el_mismo_folio_en_otra_sucursal_o_compania_no_es_duplicado() {
        let filas = vec![fila("A", "C1", "S", Some("1"), Some("F1"), 1.0), fila("A", "C2", "S", Some("1"), Some("F1"), 1.0), fila("A", "C1", "S2", Some("1"), Some("F1"), 1.0)];
        assert_eq!(duplicados(&filas, &dms(&[("A", "X")])).calificacion, 10.0);
    }

    #[test]
    fn sin_folio_de_orden_o_de_factura_no_se_evalua() {
        let filas = vec![fila("A", "C", "S", None, Some("F1"), 5.0), fila("A", "C", "S", Some("1"), Some("  "), 5.0)];
        let v = duplicados(&filas, &dms(&[("A", "X")]));
        assert!(v.dms.is_empty());
        assert_eq!(v.calificacion, 0.0);
    }

    #[test]
    fn el_dms_y_el_cubo_promedian() {
        let filas = vec![fila("A", "C", "S", Some("1"), Some("F"), 1.0), fila("B", "C", "S", Some("1"), Some("F"), 3.0)];
        let v = duplicados(&filas, &dms(&[("A", "X"), ("B", "Y")]));
        assert_eq!(v.calificacion, 7.5);
    }
}
