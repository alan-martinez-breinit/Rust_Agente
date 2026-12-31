//! Criterio de homologación del cubo «Inventario Autos».
//!
//! Por cada servidor (Company), en las filas con existencia distinta de 0:
//! - **Llenas**, con sus subatributos: Compañía (`companias`), Sucursal (`sucursal`) y Marca sucursal
//!   (`marca-sucursal`). Un valor vacío, nulo, «(vacío)» o «NULL» no cumple, y un «NA» tampoco.
//! - **Sin NA**: Tipo de vehículo (`tipo-de-vehiculo`) y Versión (`version`).
//!
//! Calificación todo o nada por servidor: 10 si todas sus dimensiones cumplen; 5 si alguna falla. El DMS promedia a sus
//! servidores y el cubo a sus DMS. Reutiliza los tipos, los ítems y el criterio de salida de Venta Autos
//! (`crate::venta_autos::homologacion`); lo que cambia son las dimensiones, su regla y la lectura con existencia.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use reqwest::Client;

use crate::artus::INDICADOR_DE_EXISTENCIA;
use crate::backend::normalizar;
use crate::venta_autos::homologacion::{
    CALIFICACION_CON_FALLA, CALIFICACION_MAXIMA, DmsHomologacion, Hallazgo, ItemDeHomologacion, ServidorHomologacion,
    VALOR_VACIO, Veredicto, celda, detalle_de_dimensiones, unidades_de_fila,
};

const SIN_SERVIDOR: &str = "(sin servidor)";
const SIN_DMS: &str = "(sin DMS)";

/// Qué se exige a una dimensión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Regla {
    /// Debe estar llena: sin vacío, nulo ni NA.
    Llena,
    /// No debe tener NA; puede estar vacía.
    SinNa,
}

/// Dimensiones del criterio: (slug en Artus, nombre para mostrar, regla).
pub const DIMENSIONES: [(&str, &str, Regla); 5] = [
    ("companias", "Compañía", Regla::Llena),
    ("sucursal", "Sucursal", Regla::Llena),
    ("marca-sucursal", "Marca sucursal", Regla::Llena),
    ("tipo-de-vehiculo", "Tipo de vehículo", Regla::SinNa),
    ("version", "Versión", Regla::SinNa),
];

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Compañía, Sucursal y Marca sucursal deben estar llenas (sin vacío, nulo ni NA); Tipo de vehículo y Versión no deben tener NA. Solo se evalúan las filas con existencia distinta de 0. El servidor vale 10 si todo cumple y 5 si algo falla.";

/// `true` si el valor incumple la regla. `None` es nulo.
pub fn incumple(regla: Regla, valor: Option<&str>) -> bool {
    match regla {
        Regla::SinNa => es_na(valor),
        Regla::Llena => es_vacio(valor) || es_na(valor),
    }
}

fn es_na(valor: Option<&str>) -> bool {
    valor.is_some_and(|texto| matches!(texto.trim().to_uppercase().as_str(), "NA" | "N/A"))
}

fn es_vacio(valor: Option<&str>) -> bool {
    match valor.map(str::trim) {
        None => true,
        Some(texto) => texto.is_empty() || texto == VALOR_VACIO || texto.eq_ignore_ascii_case("NULL"),
    }
}

/// Filas del cubo con existencia distinta de 0. Cada fila trae el servidor, las dimensiones pedidas en orden y, al final,
/// la existencia. Un valor vacío o nulo llega como `None`. Devuelve también si la lectura quedó completa.
pub async fn filas(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimensiones: &[&str],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<Vec<Option<String>>>, bool), String> {
    filas_con_indicador(http, direccion_api, token, clave_del_cubo, INDICADOR_DE_EXISTENCIA, dimensiones, desde, hasta).await
}

/// Igual que [`filas`] con el indicador de existencia que se indique (Inventario Refacciones lo llama `existencia`).
#[allow(clippy::too_many_arguments)]
pub async fn filas_con_indicador(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    indicador: &str,
    dimensiones: &[&str],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<Vec<Option<String>>>, bool), String> {
    let lectura = crate::lectura::leer_completa_con_indicador(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        indicador,
        dimensiones,
        desde,
        hasta,
    )
    .await?;
    let completa = lectura.completa;
    let filas = lectura
        .filas
        .into_iter()
        .filter(|fila| fila.unidades.abs() > 1e-9)
        .map(|fila| {
            let mut valores = fila.valores;
            valores.push(Some(fila.unidades.to_string()));
            valores
        })
        .collect();
    Ok((filas, completa))
}

/// Califica la homologación de Inventario Autos por servidor, DMS y cubo. Cada fila trae primero el servidor, luego un
/// valor por cada dimensión de [`DIMENSIONES`] y al final la existencia. `dms_de` lleva servidor → DMS.
pub fn homologacion(filas: &[Vec<Option<String>>], dms_de: &BTreeMap<String, String>) -> Veredicto {
    homologacion_de(filas, &DIMENSIONES, "Inventario Autos", dms_de)
}

/// La misma calificación para otro cubo de inventario: `dimensiones` son las que se evalúan (en el orden de las columnas
/// de cada fila, después del servidor) y `cubo` es el nombre que va en el motivo.
pub fn homologacion_de(
    filas: &[Vec<Option<String>>],
    dimensiones: &[(&str, &str, Regla)],
    cubo: &str,
    dms_de: &BTreeMap<String, String>,
) -> Veredicto {
    if filas.is_empty() {
        return Veredicto {
            calificacion: 0.0,
            filas_evaluadas: 0,
            dms: Vec::new(),
            motivo: format!("Sin filas de {cubo} con existencia en el periodo."),
        };
    }

    let mut por_servidor: BTreeMap<String, Vec<&Vec<Option<String>>>> = BTreeMap::new();
    for fila in filas {
        let servidor = fila.first().cloned().flatten().unwrap_or_else(|| SIN_SERVIDOR.to_string());
        por_servidor.entry(servidor).or_default().push(fila);
    }

    // Columnas: servidor, una por dimensión, y al final la existencia.
    let columna_unidades = dimensiones.len() + 1;
    let mut por_dms: BTreeMap<String, Vec<ServidorHomologacion>> = BTreeMap::new();
    for (servidor, filas_del_servidor) in por_servidor {
        let filas_evaluadas = filas_del_servidor.len() as i64;
        let items: Vec<ItemDeHomologacion> = dimensiones
            .iter()
            .enumerate()
            .map(|(posicion, (_, nombre, regla))| {
                let problemas: Vec<Hallazgo> = filas_del_servidor
                    .iter()
                    .filter_map(|fila| {
                        let valor = celda(fila, posicion + 1);
                        incumple(*regla, valor).then(|| Hallazgo {
                            valor: valor.map(str::trim).filter(|texto| !texto.is_empty()).unwrap_or(VALOR_VACIO).to_string(),
                            contexto: String::new(),
                            unidades: unidades_de_fila(fila, columna_unidades),
                        })
                    })
                    .collect();
                ItemDeHomologacion::desde_problemas(nombre, &problemas, filas_evaluadas)
            })
            .collect();

        let cumplen = items.iter().filter(|item| item.cumple).count();
        let calificacion = if cumplen == items.len() { CALIFICACION_MAXIMA } else { CALIFICACION_CON_FALLA };
        let nota = nota_del_servidor(&servidor, calificacion, &items);
        let dms = dms_de_servidor(dms_de, &servidor);
        por_dms.entry(dms).or_default().push(ServidorHomologacion {
            servidor,
            calificacion,
            items,
            nota,
            filas_evaluadas,
        });
    }

    let dms: Vec<DmsHomologacion> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let calificaciones: Vec<f64> = servidores.iter().map(|s| s.calificacion).collect();
            DmsHomologacion {
                dms: nombre,
                calificacion: promedio(&calificaciones),
                servidores,
            }
        })
        .collect();

    let calificaciones_de_dms: Vec<f64> = dms.iter().map(|d| d.calificacion).collect();
    let calificacion = promedio(&calificaciones_de_dms);
    let total: usize = dms.iter().map(|d| d.servidores.len()).sum();
    let con_fallas = dms
        .iter()
        .flat_map(|d| d.servidores.iter())
        .filter(|s| s.items.iter().any(|item| !item.cumple))
        .count();
    let motivo = if con_fallas == 0 {
        format!("Los {total} servidores cumplen las {} dimensiones.", dimensiones.len())
    } else {
        format!("{con_fallas} de {total} servidores tienen campos sin llenar o con NA.")
    };

    Veredicto {
        calificacion,
        filas_evaluadas: filas.len(),
        dms,
        motivo,
    }
}

/// DMS de un servidor, comparando nombres sin mayúsculas, acentos ni signos.
fn dms_de_servidor(dms_de: &BTreeMap<String, String>, servidor: &str) -> String {
    let buscado = normalizar(servidor);
    dms_de
        .iter()
        .find(|(nombre, _)| normalizar(nombre) == buscado)
        .map(|(_, dms)| dms.clone())
        .unwrap_or_else(|| SIN_DMS.to_string())
}

/// Nota del servidor: qué dimensión falla, con qué valor y en cuántas filas.
fn nota_del_servidor(servidor: &str, calificacion: f64, items: &[ItemDeHomologacion]) -> String {
    if items.iter().all(|item| item.cumple) {
        return format!("El servidor {servidor} sacó {calificacion:.2}: sus {} dimensiones cumplen.", items.len());
    }
    format!(
        "El servidor {servidor} sacó {calificacion:.2} porque tiene problemas en: {}.",
        detalle_de_dimensiones(items)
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

    #[test]
    fn llena_no_acepta_vacio_nulo_ni_na() {
        assert!(incumple(Regla::Llena, None));
        assert!(incumple(Regla::Llena, Some("")));
        assert!(incumple(Regla::Llena, Some("(vacío)")));
        assert!(incumple(Regla::Llena, Some("NULL")));
        assert!(incumple(Regla::Llena, Some("NA")));
        assert!(!incumple(Regla::Llena, Some("Chirey Gocar")));
    }

    #[test]
    fn sin_na_solo_rechaza_el_na() {
        assert!(incumple(Regla::SinNa, Some("N/A")));
        assert!(!incumple(Regla::SinNa, None));
        assert!(!incumple(Regla::SinNa, Some("")));
        assert!(!incumple(Regla::SinNa, Some("Sedan")));
    }

    fn fila(servidor: &str, valores: [Option<&str>; 5], existencia: &str) -> Vec<Option<String>> {
        let mut fila = vec![Some(servidor.to_string())];
        for valor in valores {
            fila.push(valor.map(str::to_string));
        }
        fila.push(Some(existencia.to_string()));
        fila
    }

    #[test]
    fn un_servidor_completo_vale_diez_y_uno_con_version_na_cinco() {
        let filas = vec![
            fila("A", [Some("X"), Some("S"), Some("M"), Some("Sedan"), Some("2024")], "1"),
            fila("B", [Some("X"), Some("S"), Some("M"), Some("Sedan"), Some("NA")], "2"),
        ];
        let dms = BTreeMap::from([("A".to_string(), "BPRO".to_string()), ("B".to_string(), "BPRO".to_string())]);
        let veredicto = homologacion(&filas, &dms);
        let calificaciones: Vec<f64> = veredicto.dms[0].servidores.iter().map(|s| s.calificacion).collect();
        assert_eq!(calificaciones, vec![10.0, 5.0]);
        assert_eq!(veredicto.calificacion, 7.5);
    }
}
