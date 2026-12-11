//! Criterio de información negativa o positiva del cubo «Venta Autos».
//!
//! Por compañía, el porcentaje de cancelación no debe ser mayor al 10 % de sus
//! unidades vendidas netas. Las cancelaciones son las filas de tipo de movimiento
//! «CANCELACION» (vienen con unidades negativas; se toma su valor absoluto). El
//! total es la suma de todas las unidades netas de la compañía, incluido NA.
//!
//! Calificación proporcional en tres niveles, igual que los demás criterios:
//! - Servidor: 10 × compañías que cumplen / compañías evaluadas.
//! - DMS: promedio de sus servidores.
//! - Cubo: promedio de sus DMS.
//!
//! Una compañía con cancelaciones y total ≤ 0 no cumple. La regla es pura: recibe
//! las filas ya leídas (ver [`datos`]).

pub mod datos;

use std::collections::BTreeMap;

use serde::Serialize;

/// Calificación máxima del criterio.
pub const CALIFICACION_MAXIMA: f64 = 10.0;
/// Calificación de un servidor con al menos un problema: todo o nada.
pub const CALIFICACION_CON_FALLA: f64 = 5.0;
/// Porcentaje máximo de cancelación sobre las unidades netas.
pub const LIMITE_DE_CANCELACION: f64 = 0.10;
/// Tipo de movimiento que cuenta como cancelación.
pub const TIPO_CANCELACION: &str = "CANCELACION";

const SIN_SERVIDOR: &str = "(sin servidor)";
const SIN_DMS: &str = "(sin DMS)";
const SIN_DATO: &str = "(sin dato)";

/// Una fila: servidor, compañía, tipo de movimiento y unidades netas.
#[derive(Debug, Clone)]
pub struct FilaDeMovimiento {
    pub servidor: Option<String>,
    pub compania: Option<String>,
    pub tipo_de_movimiento: Option<String>,
    pub unidades: f64,
}

/// Una compañía dentro de un servidor.
#[derive(Debug, Clone, Serialize)]
pub struct CompaniaEvaluada {
    pub compania: String,
    pub unidades_netas: f64,
    pub unidades_canceladas: f64,
    pub porcentaje_cancelacion: f64,
    pub cumple: bool,
    /// Filas de la compañía en el periodo que se revisaron. `null` si no se pudo medir.
    pub filas_evaluadas: Option<i64>,
}

/// Un servidor y sus compañías.
#[derive(Debug, Clone, Serialize)]
pub struct ServidorNegativaPositiva {
    pub servidor: String,
    pub calificacion: f64,
    pub companias: Vec<CompaniaEvaluada>,
    /// Filas del servidor que se revisaron (suma de sus compañías).
    pub filas_evaluadas: i64,
}

/// Un DMS: promedio de sus servidores.
#[derive(Debug, Clone, Serialize)]
pub struct DmsNegativaPositiva {
    pub dms: String,
    pub calificacion: f64,
    pub servidores: Vec<ServidorNegativaPositiva>,
}

/// Resultado del criterio para un cliente: promedio de sus DMS.
#[derive(Debug, Clone)]
pub struct Veredicto {
    pub calificacion: f64,
    pub dms: Vec<DmsNegativaPositiva>,
    pub motivo: String,
}

/// Califica información negativa o positiva por servidor, DMS y cubo.
pub fn negativa_o_positiva(filas: &[FilaDeMovimiento], dms_de: &BTreeMap<String, String>) -> Veredicto {
    // Totales y cancelaciones por (servidor, compañía).
    let mut totales: BTreeMap<(String, String), (f64, f64, i64)> = BTreeMap::new();
    for fila in filas {
        let clave = (
            fila.servidor.clone().unwrap_or_else(|| SIN_SERVIDOR.to_string()),
            fila.compania.clone().unwrap_or_else(|| SIN_DATO.to_string()),
        );
        let (netas, canceladas, filas_evaluadas) = totales.entry(clave).or_insert((0.0, 0.0, 0));
        *filas_evaluadas += 1;
        *netas += fila.unidades;
        if es_cancelacion(fila.tipo_de_movimiento.as_deref()) {
            *canceladas += fila.unidades.abs();
        }
    }

    // Agrupa por servidor con sus compañías evaluadas.
    let mut por_servidor: BTreeMap<String, Vec<CompaniaEvaluada>> = BTreeMap::new();
    for ((servidor, compania), (netas, canceladas, filas)) in totales {
        por_servidor.entry(servidor).or_default().push(compania_evaluada(compania, netas, canceladas, filas));
    }

    let mut por_dms: BTreeMap<String, Vec<ServidorNegativaPositiva>> = BTreeMap::new();
    for (servidor, companias) in por_servidor {
        if companias.is_empty() {
            continue;
        }
        let cumplen = companias.iter().filter(|c| c.cumple).count();
        let calificacion = if cumplen == companias.len() { CALIFICACION_MAXIMA } else { CALIFICACION_CON_FALLA };
        let dms = dms_de.get(&servidor).cloned().unwrap_or_else(|| SIN_DMS.to_string());
        let filas_evaluadas: i64 = companias.iter().filter_map(|c| c.filas_evaluadas).sum();
        por_dms.entry(dms).or_default().push(ServidorNegativaPositiva {
            servidor,
            calificacion,
            companias,
            filas_evaluadas,
        });
    }

    let dms: Vec<DmsNegativaPositiva> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let calificaciones: Vec<f64> = servidores.iter().map(|s| s.calificacion).collect();
            DmsNegativaPositiva {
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
            motivo: "Sin compañías con unidades en el periodo.".to_string(),
        };
    }

    let calificaciones_de_dms: Vec<f64> = dms.iter().map(|d| d.calificacion).collect();
    let calificacion = promedio(&calificaciones_de_dms);

    let total_companias: usize = dms
        .iter()
        .flat_map(|d| d.servidores.iter())
        .map(|s| s.companias.len())
        .sum();
    let que_fallan: usize = dms
        .iter()
        .flat_map(|d| d.servidores.iter())
        .flat_map(|s| s.companias.iter())
        .filter(|c| !c.cumple)
        .count();
    let motivo = format!(
        "{que_fallan} de {total_companias} compañías tienen más de {}% de cancelación sobre sus unidades netas.",
        (LIMITE_DE_CANCELACION * 100.0).round()
    );

    Veredicto {
        calificacion,
        dms,
        motivo,
    }
}

fn compania_evaluada(compania: String, netas: f64, canceladas: f64, filas_evaluadas: i64) -> CompaniaEvaluada {
    let porcentaje = if netas > 0.0 { canceladas / netas } else { 0.0 };
    // Con cancelaciones y sin total positivo, el porcentaje no es válido: no cumple.
    let cumple = if netas > 0.0 {
        porcentaje <= LIMITE_DE_CANCELACION + 1e-9
    } else {
        canceladas == 0.0
    };
    CompaniaEvaluada {
        compania,
        unidades_netas: netas,
        unidades_canceladas: canceladas,
        porcentaje_cancelacion: redondear_a_dos(porcentaje * 100.0),
        cumple,
        filas_evaluadas: Some(filas_evaluadas),
    }
}

fn es_cancelacion(tipo: Option<&str>) -> bool {
    tipo.is_some_and(|texto| texto.trim().eq_ignore_ascii_case(TIPO_CANCELACION))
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

    fn fila(servidor: &str, compania: &str, tipo: &str, unidades: f64) -> FilaDeMovimiento {
        FilaDeMovimiento {
            servidor: Some(servidor.to_string()),
            compania: Some(compania.to_string()),
            tipo_de_movimiento: Some(tipo.to_string()),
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
    fn cancelaciones_bajas_cumplen() {
        // 5 canceladas de 100 netas => 5%.
        let filas = vec![fila("A", "C1", "FACTURACION", 105.0), fila("A", "C1", "CANCELACION", -5.0)];
        let veredicto = negativa_o_positiva(&filas, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 10.0);
    }

    #[test]
    fn exactamente_diez_por_ciento_cumple() {
        // 110 facturadas, 10 canceladas: netas 100, cancelación 10%.
        let filas = vec![fila("A", "C1", "FACTURACION", 110.0), fila("A", "C1", "CANCELACION", -10.0)];
        let veredicto = negativa_o_positiva(&filas, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 10.0);
    }

    #[test]
    fn mas_de_diez_por_ciento_no_cumple() {
        // 20 canceladas de 100 netas => 20%.
        let filas = vec![fila("A", "C1", "FACTURACION", 120.0), fila("A", "C1", "CANCELACION", -20.0)];
        let veredicto = negativa_o_positiva(&filas, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 5.0);
    }

    #[test]
    fn la_calificacion_del_servidor_es_proporcional_por_compania() {
        // C1 cumple (5%), C2 no (50%) => 5.
        let filas = vec![
            fila("A", "C1", "FACTURACION", 105.0),
            fila("A", "C1", "CANCELACION", -5.0),
            fila("A", "C2", "FACTURACION", 50.0),
            fila("A", "C2", "CANCELACION", -50.0),
        ];
        let veredicto = negativa_o_positiva(&filas, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 5.0);
    }

    #[test]
    fn cancelaciones_sin_total_positivo_no_cumplen() {
        let filas = vec![fila("A", "C1", "CANCELACION", -3.0), fila("A", "C1", "FACTURACION", 2.0)];
        let veredicto = negativa_o_positiva(&filas, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 5.0);
    }

    #[test]
    fn el_dms_y_el_cubo_promedian() {
        // DMS X: servidor A cumple (10). DMS Y: servidor B no cumple (0). Cubo = 5.
        let filas = vec![
            fila("A", "C1", "FACTURACION", 100.0),
            fila("B", "C2", "FACTURACION", 50.0),
            fila("B", "C2", "CANCELACION", -50.0),
        ];
        let veredicto = negativa_o_positiva(&filas, &dms(&[("A", "X"), ("B", "Y")]));
        assert_eq!(veredicto.dms.len(), 2);
        assert_eq!(veredicto.calificacion, 7.5);
    }

    #[test]
    fn sin_filas_vale_cero() {
        let veredicto = negativa_o_positiva(&[], &BTreeMap::new());
        assert_eq!(veredicto.calificacion, 0.0);
    }
}
