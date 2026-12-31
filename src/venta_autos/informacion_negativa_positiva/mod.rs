//! Criterio de información negativa o positiva del cubo «Venta Autos».
//!
//! Por compañía, el porcentaje de cancelación no debe ser mayor al 10 %. Se calcula como en la tabla de Artus
//! (tipo de movimiento contra «Uds Vendidas»):
//!
//! ```text
//! Total          80        = unidades vendidas netas (facturación − cancelaciones)
//! CANCELACION    -5
//! FACTURACION    85
//!
//! -5 / 80 = -0.0625 × 100 = -6.25 × -1 = 6.25 %   →  no llega al 10 %
//! ```
//!
//! - Total: la suma de las unidades de todos los movimientos de la compañía.
//! - Cancelaciones: la suma de las unidades de los movimientos «CANCELACION» (vienen negativas).
//! - El signo no cuenta: si el cociente sale negativo se multiplica por −1; si sale positivo, por 1.
//! - Tope de 100 %: un porcentaje de cancelación no pasa de 100. Si las cancelaciones superan al Total (3 facturadas
//!   y 2 canceladas dejan un Total de 1 y la fórmula da 200 %) o no hay Total positivo, vale 100 % y no cumple;
//!   la nota dice las unidades reales y lo que daba la fórmula.
//!
//! Calificación en tres niveles, igual que los demás criterios:
//! - Servidor, todo o nada: 10 si todas sus compañías cumplen; 5 si alguna no.
//! - DMS: promedio de sus servidores.
//! - Cubo: promedio de sus DMS.
//!
//! La regla es pura: recibe las filas ya leídas (ver [`datos`]).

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
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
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
    /// Total: unidades vendidas netas de la compañía (todos los movimientos); es la base del porcentaje.
    pub unidades_netas: f64,
    /// Cancelaciones, en valor absoluto.
    pub unidades_canceladas: f64,
    /// Cancelaciones ÷ Total, en %, sin signo y con tope de 100.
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
    /// Por qué sacó esa calificación y qué compañías pasan del límite, con sus unidades.
    pub nota: String,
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
    // Por (servidor, compañía): Total (todos los movimientos), cancelaciones y filas.
    let mut totales: BTreeMap<(String, String), Acumulado> = BTreeMap::new();
    for fila in filas {
        let clave = (
            fila.servidor.clone().unwrap_or_else(|| SIN_SERVIDOR.to_string()),
            fila.compania.clone().unwrap_or_else(|| SIN_DATO.to_string()),
        );
        let acumulado = totales.entry(clave).or_default();
        acumulado.filas += 1;
        acumulado.total += fila.unidades;
        if es_cancelacion(fila.tipo_de_movimiento.as_deref()) {
            acumulado.cancelaciones += fila.unidades;
        }
    }

    // Agrupa por servidor con sus compañías evaluadas.
    let mut por_servidor: BTreeMap<String, Vec<CompaniaEvaluada>> = BTreeMap::new();
    for ((servidor, compania), acumulado) in totales {
        por_servidor.entry(servidor).or_default().push(compania_evaluada(compania, acumulado));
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
        let nota = nota_del_servidor(&servidor, calificacion, &companias);
        por_dms.entry(dms).or_default().push(ServidorNegativaPositiva {
            servidor,
            calificacion,
            companias,
            nota,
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

/// Lo que se acumula de una compañía mientras se recorren las filas.
#[derive(Default)]
struct Acumulado {
    /// Total: suma de las unidades de todos los movimientos.
    total: f64,
    /// Suma de las unidades de los movimientos «CANCELACION» (negativa, como en Artus).
    cancelaciones: f64,
    filas: i64,
}

/// Porcentaje de cancelación de la fórmula, sin tope: |cancelaciones ÷ Total|. `None` si el Total no es positivo
/// (no hay contra qué medir).
fn porcentaje_de_la_formula(total: f64, canceladas: f64) -> Option<f64> {
    if total > 0.0 {
        Some(canceladas / total * 100.0)
    } else {
        None
    }
}

fn compania_evaluada(compania: String, acumulado: Acumulado) -> CompaniaEvaluada {
    let Acumulado { total, cancelaciones, filas } = acumulado;
    // El signo no cuenta: -5 / 80 = -6.25 → × -1 → 6.25.
    let canceladas = cancelaciones.abs();
    // Sin Total positivo y con cancelaciones no hay contra qué medir: vale 100 % (sin ellas, 0 %). Nunca pasa de 100 %.
    let porcentaje = match porcentaje_de_la_formula(total, canceladas) {
        Some(porcentaje) => porcentaje.min(100.0),
        None if canceladas > 0.0 => 100.0,
        None => 0.0,
    };
    let cumple = porcentaje <= LIMITE_DE_CANCELACION * 100.0 + 1e-9;
    CompaniaEvaluada {
        compania,
        unidades_netas: total,
        unidades_canceladas: canceladas,
        porcentaje_cancelacion: redondear_a_dos(porcentaje),
        cumple,
        filas_evaluadas: Some(filas),
    }
}

/// «El servidor X sacó 5.00 porque estas compañías pasan del 10 %: Y (4 canceladas de 22 netas = 18.18 %).»
fn nota_del_servidor(servidor: &str, calificacion: f64, companias: &[CompaniaEvaluada]) -> String {
    let limite = (LIMITE_DE_CANCELACION * 100.0).round();
    let fallan: Vec<String> = companias
        .iter()
        .filter(|compania| !compania.cumple)
        .map(|compania| {
            let aclaracion = match porcentaje_de_la_formula(compania.unidades_netas, compania.unidades_canceladas) {
                None => ", sin unidades netas en el mes".to_string(),
                Some(real) if real > 100.0 => format!(", la fórmula da {} %: tope de 100 %", redondear_a_dos(real)),
                Some(_) => String::new(),
            };
            format!(
                "{} ({} canceladas de {} netas = {} %{aclaracion})",
                compania.compania,
                unidades(compania.unidades_canceladas),
                unidades(compania.unidades_netas),
                compania.porcentaje_cancelacion
            )
        })
        .collect();
    if fallan.is_empty() {
        format!(
            "El servidor {servidor} sacó {calificacion:.2}: ninguna de sus {} compañías pasa del {limite} % de cancelaciones sobre sus unidades netas.",
            companias.len()
        )
    } else {
        format!(
            "El servidor {servidor} sacó {calificacion:.2} porque estas compañías pasan del {limite} % de cancelaciones sobre sus unidades netas: {}.",
            fallan.join("; ")
        )
    }
}

/// Unidades sin decimales cuando son enteras (26, no 26.0).
fn unidades(valor: f64) -> String {
    if (valor - valor.round()).abs() < 1e-9 {
        format!("{}", valor.round() as i64)
    } else {
        format!("{valor}")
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
    fn el_ejemplo_de_la_tabla_de_artus_da_6_25_por_ciento() {
        // Total 80 = FACTURACION 85 + CANCELACION -5: -5 / 80 = -0.0625 × 100 = -6.25 × -1 = 6.25 %.
        let filas = vec![fila("A", "C1", "FACTURACION", 85.0), fila("A", "C1", "CANCELACION", -5.0)];
        let veredicto = negativa_o_positiva(&filas, &dms(&[("A", "X")]));
        let compania = &veredicto.dms[0].servidores[0].companias[0];
        assert_eq!(compania.unidades_netas, 80.0);
        assert_eq!(compania.unidades_canceladas, 5.0);
        assert_eq!(compania.porcentaje_cancelacion, 6.25);
        assert!(compania.cumple);
        assert_eq!(veredicto.calificacion, 10.0);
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
    fn el_porcentaje_nunca_pasa_de_cien_y_la_nota_dice_lo_que_daba_la_formula() {
        // Plasencia Mingsan: 3 facturadas y 2 canceladas => Total 1 => la fórmula da 200 %; se muestra el tope de 100 %.
        let filas = vec![fila("GAC", "Mingsan", "FACTURACION", 3.0), fila("GAC", "Mingsan", "CANCELACION", -2.0)];
        let veredicto = negativa_o_positiva(&filas, &dms(&[("GAC", "X")]));
        let servidor = &veredicto.dms[0].servidores[0];
        let compania = &servidor.companias[0];
        assert_eq!(compania.unidades_netas, 1.0);
        assert_eq!(compania.unidades_canceladas, 2.0);
        assert_eq!(compania.porcentaje_cancelacion, 100.0);
        assert!(!compania.cumple);
        assert!(
            servidor.nota.contains("Mingsan (2 canceladas de 1 netas = 100 %, la fórmula da 200 %: tope de 100 %)"),
            "nota: {}",
            servidor.nota
        );
    }

    #[test]
    fn sin_unidades_netas_y_con_cancelaciones_vale_cien_por_ciento() {
        // 1 facturada y 1 cancelada: Total 0, no hay contra qué medir.
        let filas = vec![fila("A", "C1", "FACTURACION", 1.0), fila("A", "C1", "CANCELACION", -1.0)];
        let veredicto = negativa_o_positiva(&filas, &dms(&[("A", "X")]));
        let servidor = &veredicto.dms[0].servidores[0];
        assert_eq!(servidor.companias[0].porcentaje_cancelacion, 100.0);
        assert!(!servidor.companias[0].cumple);
        assert!(servidor.nota.contains("sin unidades netas en el mes"), "nota: {}", servidor.nota);
    }

    #[test]
    fn sin_cancelaciones_el_porcentaje_es_cero_y_cumple() {
        let filas = vec![fila("A", "C1", "FACTURACION", 7.0), fila("A", "C1", "NA", 0.0)];
        let veredicto = negativa_o_positiva(&filas, &dms(&[("A", "X")]));
        let servidor = &veredicto.dms[0].servidores[0];
        assert_eq!(servidor.companias[0].porcentaje_cancelacion, 0.0);
        assert!(servidor.companias[0].cumple);
        assert!(servidor.nota.contains("ninguna de sus 1 compañías"), "nota: {}", servidor.nota);
    }

    #[test]
    fn el_tipo_de_movimiento_se_reconoce_sin_importar_mayusculas() {
        // Algunos clientes (Plasencia I, Vanguardia) mandan «Cancelacion» y «Facturacion».
        let filas = vec![fila("A", "C1", "Facturacion", 110.0), fila("A", "C1", "Cancelacion", -10.0)];
        let veredicto = negativa_o_positiva(&filas, &dms(&[("A", "X")]));
        let compania = &veredicto.dms[0].servidores[0].companias[0];
        assert_eq!(compania.unidades_canceladas, 10.0);
        assert_eq!(compania.unidades_netas, 100.0);
        assert_eq!(compania.porcentaje_cancelacion, 10.0);
    }

    #[test]
    fn la_nota_dice_que_companias_pasan_del_limite_con_sus_unidades() {
        // Quiter, compañía 04: Total 22 (26 facturadas − 4 canceladas): 4 / 22 = 18.18 %.
        let filas = vec![
            fila("Quiter", "03. Sena", "FACTURACION", 100.0),
            fila("Quiter", "03. Sena", "CANCELACION", -4.0),
            fila("Quiter", "04. Sureste", "FACTURACION", 26.0),
            fila("Quiter", "04. Sureste", "CANCELACION", -4.0),
        ];
        let veredicto = negativa_o_positiva(&filas, &dms(&[("Quiter", "QUITER")]));
        let servidor = &veredicto.dms[0].servidores[0];
        assert_eq!(servidor.calificacion, 5.0);
        assert!(
            servidor.nota.contains("04. Sureste (4 canceladas de 22 netas = 18.18 %)") && !servidor.nota.contains("03. Sena"),
            "nota: {}",
            servidor.nota
        );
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
