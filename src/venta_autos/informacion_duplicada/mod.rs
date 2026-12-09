//! Criterio de información duplicada del cubo «Venta Autos».
//!
//! Se agrupan las unidades vendidas por VIN, sucursal y compañía, excluyendo las
//! filas de tipo de venta «Intercambio». Un grupo es duplicado si su suma de
//! unidades es mayor a 1. Las filas sin VIN no entran al cálculo.
//!
//! Calificación proporcional en tres niveles, igual que los demás criterios:
//! - Servidor: 10 × grupos sin duplicado / grupos evaluados.
//! - DMS: promedio de sus servidores.
//! - Cubo: promedio de sus DMS.
//!
//! La regla es pura: recibe las filas ya leídas (ver [`datos`]).

pub mod datos;

use std::collections::BTreeMap;

use serde::Serialize;

/// Calificación máxima del criterio.
pub const CALIFICACION_MAXIMA: f64 = 10.0;
/// Suma máxima de unidades por grupo (VIN, sucursal, compañía).
pub const MAXIMO_POR_GRUPO: f64 = 1.0;
/// Tipo de venta que se excluye del cálculo.
pub const TIPO_EXCLUIDO: &str = "Intercambio";

const SIN_SERVIDOR: &str = "(sin servidor)";
const SIN_DMS: &str = "(sin DMS)";
const SIN_DATO: &str = "(sin dato)";

/// Una fila de la consulta: servidor, VIN, sucursal, compañía, tipo de venta y unidades.
#[derive(Debug, Clone)]
pub struct FilaDeUnidades {
    pub servidor: Option<String>,
    pub vin: Option<String>,
    pub sucursal: Option<String>,
    pub companias: Option<String>,
    pub tipo_de_venta: Option<String>,
    pub unidades: f64,
}

/// Un grupo (VIN, sucursal, compañía) con más de una unidad.
#[derive(Debug, Clone, Serialize)]
pub struct GrupoDuplicado {
    pub vin: String,
    pub sucursal: String,
    pub companias: String,
    pub unidades: f64,
}

/// Un servidor: grupos evaluados, los duplicados y su calificación.
#[derive(Debug, Clone, Serialize)]
pub struct ServidorDuplicado {
    pub servidor: String,
    pub calificacion: f64,
    pub grupos_evaluados: usize,
    pub duplicados: Vec<GrupoDuplicado>,
}

/// Un DMS: promedio de sus servidores.
#[derive(Debug, Clone, Serialize)]
pub struct DmsDuplicado {
    pub dms: String,
    pub calificacion: f64,
    pub servidores: Vec<ServidorDuplicado>,
}

/// Resultado del criterio para un cliente: promedio de sus DMS.
#[derive(Debug, Clone)]
pub struct Veredicto {
    pub calificacion: f64,
    pub dms: Vec<DmsDuplicado>,
    pub motivo: String,
}

/// Califica información duplicada por servidor, DMS y cubo.
pub fn duplicados(filas: &[FilaDeUnidades], dms_de: &BTreeMap<String, String>) -> Veredicto {
    // Suma de unidades por (servidor, VIN, sucursal, compañía), sin Intercambio ni filas sin VIN.
    let mut sumas: BTreeMap<(String, String, String, String), f64> = BTreeMap::new();
    for fila in filas {
        if es_intercambio(fila.tipo_de_venta.as_deref()) {
            continue;
        }
        let Some(vin) = fila.vin.clone() else {
            continue;
        };
        let clave = (
            fila.servidor.clone().unwrap_or_else(|| SIN_SERVIDOR.to_string()),
            vin,
            fila.sucursal.clone().unwrap_or_else(|| SIN_DATO.to_string()),
            fila.companias.clone().unwrap_or_else(|| SIN_DATO.to_string()),
        );
        *sumas.entry(clave).or_insert(0.0) += fila.unidades;
    }

    // Agrupa por servidor.
    let mut por_servidor: BTreeMap<String, Vec<GrupoDuplicado>> = BTreeMap::new();
    for ((servidor, vin, sucursal, companias), unidades) in sumas {
        let grupo = GrupoDuplicado {
            vin,
            sucursal,
            companias,
            unidades,
        };
        por_servidor.entry(servidor).or_default().push(grupo);
    }

    let mut por_dms: BTreeMap<String, Vec<ServidorDuplicado>> = BTreeMap::new();
    let mut grupos_evaluados_total = 0usize;
    let mut grupos_duplicados_total = 0usize;
    for (servidor, grupos) in por_servidor {
        let evaluados = grupos.len();
        if evaluados == 0 {
            continue;
        }
        let duplicados: Vec<GrupoDuplicado> = grupos
            .into_iter()
            .filter(|grupo| grupo.unidades > MAXIMO_POR_GRUPO + 1e-9)
            .collect();
        let sin_duplicado = evaluados - duplicados.len();
        let calificacion = redondear_a_dos(CALIFICACION_MAXIMA * sin_duplicado as f64 / evaluados as f64);

        grupos_evaluados_total += evaluados;
        grupos_duplicados_total += duplicados.len();

        let dms = dms_de.get(&servidor).cloned().unwrap_or_else(|| SIN_DMS.to_string());
        por_dms.entry(dms).or_default().push(ServidorDuplicado {
            servidor,
            calificacion,
            grupos_evaluados: evaluados,
            duplicados,
        });
    }

    let dms: Vec<DmsDuplicado> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let calificaciones: Vec<f64> = servidores.iter().map(|s| s.calificacion).collect();
            DmsDuplicado {
                dms: nombre,
                calificacion: promedio(&calificaciones),
                servidores,
            }
        })
        .collect();

    if dms.is_empty() {
        return Veredicto {
            calificacion: 0.0,
            dms,
            motivo: "Sin grupos VIN-sucursal-compañía evaluables en el periodo.".to_string(),
        };
    }

    let calificaciones_de_dms: Vec<f64> = dms.iter().map(|d| d.calificacion).collect();
    let calificacion = promedio(&calificaciones_de_dms);
    let motivo = format!(
        "{grupos_duplicados_total} de {grupos_evaluados_total} grupos VIN-sucursal-compañía tienen más de {MAXIMO_POR_GRUPO} unidad vendida (sin {TIPO_EXCLUIDO})."
    );

    Veredicto {
        calificacion,
        dms,
        motivo,
    }
}

fn es_intercambio(tipo: Option<&str>) -> bool {
    tipo.is_some_and(|texto| texto.trim().eq_ignore_ascii_case(TIPO_EXCLUIDO))
}

/// Promedio redondeado a dos decimales. Lista vacía = 0.
fn promedio(valores: &[f64]) -> f64 {
    if valores.is_empty() {
        return 0.0;
    }
    let suma: f64 = valores.iter().sum();
    redondear_a_dos(suma / valores.len() as f64)
}

fn redondear_a_dos(valor: f64) -> f64 {
    (valor * 100.0).round() / 100.0
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn fila(servidor: &str, vin: &str, sucursal: &str, tipo: &str, unidades: f64) -> FilaDeUnidades {
        FilaDeUnidades {
            servidor: Some(servidor.to_string()),
            vin: Some(vin.to_string()),
            sucursal: Some(sucursal.to_string()),
            companias: Some("Allocation".to_string()),
            tipo_de_venta: Some(tipo.to_string()),
            unidades,
        }
    }

    fn dms(pares: &[(&str, &str)]) -> BTreeMap<String, String> {
        pares
            .iter()
            .map(|(servidor, dms)| (servidor.to_string(), dms.to_string()))
            .collect()
    }

    #[test]
    fn sin_duplicados_vale_diez() {
        let filas = vec![fila("A", "V1", "S1", "Menudeo", 1.0), fila("A", "V2", "S1", "Menudeo", 1.0)];
        let veredicto = duplicados(&filas, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 10.0);
        assert!(veredicto.dms[0].servidores[0].duplicados.is_empty());
    }

    #[test]
    fn un_vin_con_mas_de_una_unidad_es_duplicado() {
        // Dos grupos: uno con 2 unidades (duplicado) y otro con 1 => 5.
        let filas = vec![
            fila("A", "V1", "S1", "Menudeo", 1.0),
            fila("A", "V1", "S1", "Corporativas", 1.0),
            fila("A", "V2", "S1", "Menudeo", 1.0),
        ];
        let veredicto = duplicados(&filas, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 5.0);
        assert_eq!(veredicto.dms[0].servidores[0].duplicados.len(), 1);
    }

    #[test]
    fn el_intercambio_no_cuenta() {
        // V1: Intercambio + Menudeo = 1 sin Intercambio => no es duplicado.
        let filas = vec![
            fila("A", "V1", "S1", "Intercambio", 1.0),
            fila("A", "V1", "S1", "Menudeo", 1.0),
        ];
        let veredicto = duplicados(&filas, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 10.0);
    }

    #[test]
    fn la_misma_vin_en_otra_sucursal_es_otro_grupo() {
        let filas = vec![fila("A", "V1", "S1", "Menudeo", 1.0), fila("A", "V1", "S2", "Menudeo", 1.0)];
        let veredicto = duplicados(&filas, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 10.0);
    }

    #[test]
    fn suma_de_medias_unidades_no_es_duplicado() {
        let filas = vec![fila("A", "V1", "S1", "Menudeo", 0.5), fila("A", "V1", "S1", "Menudeo", 0.5)];
        let veredicto = duplicados(&filas, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 10.0);
    }

    #[test]
    fn filas_sin_vin_no_entran() {
        let mut sin_vin = fila("A", "V1", "S1", "Menudeo", 3.0);
        sin_vin.vin = None;
        let filas = vec![sin_vin, fila("A", "V2", "S1", "Menudeo", 1.0)];
        let veredicto = duplicados(&filas, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 10.0);
    }

    #[test]
    fn el_dms_y_el_cubo_promedian() {
        // DMS X: servidor A sin duplicados => 10. DMS Y: servidor B con su único grupo duplicado => 0. Cubo = 5.
        let filas = vec![
            fila("A", "V1", "S1", "Menudeo", 1.0),
            fila("B", "V9", "S1", "Menudeo", 2.0),
        ];
        let veredicto = duplicados(&filas, &dms(&[("A", "X"), ("B", "Y")]));
        assert_eq!(veredicto.dms.len(), 2);
        assert_eq!(veredicto.calificacion, 5.0);
    }

    #[test]
    fn sin_filas_vale_cero() {
        let veredicto = duplicados(&[], &BTreeMap::new());
        assert_eq!(veredicto.calificacion, 0.0);
    }
}
