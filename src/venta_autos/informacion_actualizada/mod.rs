//! Rúbrica del cubo «Venta Autos». Criterio 1: información actualizada.
//!
//! Calificación proporcional en tres niveles:
//! - Servidor (Company): 10 si su `dia` más reciente con unidades llega al día
//!   hábil anterior (o después), 5 si no.
//! - DMS: promedio de sus servidores.
//! - Cubo: promedio de sus DMS.
//!
//! Sin servidores, el cubo vale 0. Esta parte es pura: no hace red ni lee
//! archivos, solo califica datos ya obtenidos.

use std::collections::BTreeMap;

use chrono::NaiveDate;

use crate::calendario::{formato_dia, leer_dia};

/// Calificación máxima de un servidor, de un DMS y del cubo.
pub const CALIFICACION_MAXIMA: f64 = 10.0;
/// Calificación de un servidor que no llega al día hábil anterior (o que no trae un día válido).
pub const CALIFICACION_ATRASADO: f64 = 5.0;

/// Un servidor con los `dia` en los que reportó unidades y el DMS al que pertenece.
#[derive(Debug, Clone)]
pub struct ServidorObservado {
    pub servidor: String,
    pub dias: Vec<String>,
    /// Unidades netas del servidor en la ventana de revisión: las que se revisaron para la fecha.
    pub unidades: i64,
    pub dms: String,
}

/// Veredicto de un servidor.
#[derive(Debug, Clone)]
pub struct VeredictoDeServidor {
    pub servidor: String,
    pub ultimo_dia: Option<NaiveDate>,
    pub al_dia: bool,
    /// 10 si está al día, 5 si no.
    pub calificacion: f64,
    /// Unidades con fecha considerada (las de la ventana).
    pub filas_evaluadas: i64,
}

/// Veredicto de un DMS: promedio de sus servidores.
#[derive(Debug, Clone)]
pub struct VeredictoDeDms {
    pub dms: String,
    pub calificacion: f64,
    pub servidores: Vec<VeredictoDeServidor>,
}

/// Resultado del criterio para un cliente: promedio de sus DMS.
#[derive(Debug, Clone)]
pub struct Veredicto {
    pub calificacion: f64,
    pub dms: Vec<VeredictoDeDms>,
    pub motivo: String,
}

/// Califica «información actualizada» por servidor, DMS y cubo.
pub fn informacion_actualizada(
    observados: &[ServidorObservado],
    fecha_esperada: NaiveDate,
) -> Veredicto {
    let mut por_dms: BTreeMap<String, Vec<VeredictoDeServidor>> = BTreeMap::new();
    for observado in observados {
        let ultimo_dia = observado
            .dias
            .iter()
            .filter_map(|dia| leer_dia(dia))
            .max();
        let al_dia = ultimo_dia.is_some_and(|dia| dia >= fecha_esperada);
        por_dms
            .entry(observado.dms.clone())
            .or_default()
            .push(VeredictoDeServidor {
                servidor: observado.servidor.clone(),
                ultimo_dia,
                al_dia,
                calificacion: if al_dia { CALIFICACION_MAXIMA } else { CALIFICACION_ATRASADO },
                filas_evaluadas: observado.unidades,
            });
    }

    let dms: Vec<VeredictoDeDms> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let calificaciones: Vec<f64> = servidores.iter().map(|s| s.calificacion).collect();
            VeredictoDeDms {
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
            motivo: "Sin servidores con unidades vendidas en la ventana.".to_string(),
        };
    }

    let calificaciones_de_dms: Vec<f64> = dms.iter().map(|d| d.calificacion).collect();
    let calificacion = promedio(&calificaciones_de_dms);

    let atrasados: Vec<&str> = dms
        .iter()
        .flat_map(|d| d.servidores.iter())
        .filter(|s| !s.al_dia)
        .map(|s| s.servidor.as_str())
        .collect();
    let total: usize = dms.iter().map(|d| d.servidores.len()).sum();
    let motivo = if atrasados.is_empty() {
        format!(
            "Los {total} servidores llegan al día hábil anterior ({}).",
            formato_dia(fecha_esperada)
        )
    } else {
        format!(
            "{} de {total} servidores no llegan al día hábil anterior ({}): {}.",
            atrasados.len(),
            formato_dia(fecha_esperada),
            atrasados.join(", ")
        )
    };

    Veredicto {
        calificacion,
        dms,
        motivo,
    }
}

/// Promedio redondeado a dos decimales. Lista vacía = 0.
fn promedio(valores: &[f64]) -> f64 {
    if valores.is_empty() {
        return 0.0;
    }
    let suma: f64 = valores.iter().sum();
    ((suma / valores.len() as f64) * 100.0).round() / 100.0
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn dia(anio: i32, mes: u32, numero: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(anio, mes, numero).expect("fecha válida")
    }

    fn servidor(nombre: &str, dms: &str, dias: &[&str]) -> ServidorObservado {
        ServidorObservado {
            servidor: nombre.to_string(),
            dias: dias.iter().map(|d| d.to_string()).collect(),
            unidades: 0,
            dms: dms.to_string(),
        }
    }

    fn esperado() -> NaiveDate {
        dia(2026, 12, 7)
    }

    #[test]
    fn todos_al_dia_valen_diez() {
        let observados = vec![
            servidor("A", "BPRO", &["2026/12/05", "2026/12/07"]),
            servidor("B", "TXT", &["2026/12/07"]),
        ];
        assert_eq!(informacion_actualizada(&observados, esperado()).calificacion, 10.0);
    }

    #[test]
    fn el_dms_es_el_promedio_de_sus_servidores() {
        // DMS BPRO: 10 y 5 => 7.5. Cubo con un solo DMS => 7.5.
        let observados = vec![
            servidor("A", "BPRO", &["2026/12/07"]),
            servidor("B", "BPRO", &["2026/12/01"]),
        ];
        let veredicto = informacion_actualizada(&observados, esperado());
        assert_eq!(veredicto.dms[0].calificacion, 7.5);
        assert_eq!(veredicto.calificacion, 7.5);
    }

    #[test]
    fn el_cubo_es_el_promedio_de_sus_dms() {
        // BPRO: [10] => 10. TXT: [5, 5] => 5. Cubo = (10 + 5) / 2 = 7.5.
        let observados = vec![
            servidor("A", "BPRO", &["2026/12/07"]),
            servidor("B", "TXT", &["2026/12/01"]),
            servidor("C", "TXT", &["2026/11/30"]),
        ];
        let veredicto = informacion_actualizada(&observados, esperado());
        assert_eq!(veredicto.dms.len(), 2);
        assert_eq!(veredicto.calificacion, 7.5);
    }

    #[test]
    fn un_dms_con_tres_servidores_al_dia_de_cuatro_redondea() {
        // DMS con 10, 10, 10, 5 => 8.75.
        let observados = vec![
            servidor("A", "X", &["2026/12/07"]),
            servidor("B", "X", &["2026/12/07"]),
            servidor("C", "X", &["2026/12/07"]),
            servidor("D", "X", &["2026/12/04"]),
        ];
        assert_eq!(informacion_actualizada(&observados, esperado()).calificacion, 8.75);
    }

    #[test]
    fn usa_el_dia_mas_reciente_del_servidor() {
        let observados = vec![servidor("A", "X", &["2026/11/30", "2026/12/07"])];
        assert_eq!(informacion_actualizada(&observados, esperado()).calificacion, 10.0);
    }

    #[test]
    fn un_dia_adelantado_cuenta_como_al_dia() {
        let observados = vec![servidor("A", "X", &["2026/12/08"])];
        assert_eq!(informacion_actualizada(&observados, esperado()).calificacion, 10.0);
    }

    #[test]
    fn sin_servidores_vale_cero() {
        let veredicto = informacion_actualizada(&[], esperado());
        assert_eq!(veredicto.calificacion, 0.0);
        assert!(veredicto.dms.is_empty());
    }

    #[test]
    fn un_servidor_sin_fecha_valida_vale_cinco() {
        let observados = vec![servidor("A", "X", &["2026/12/07"]), servidor("B", "X", &["basura"])];
        let veredicto = informacion_actualizada(&observados, esperado());
        assert_eq!(veredicto.dms[0].servidores[1].calificacion, 5.0);
        assert_eq!(veredicto.calificacion, 7.5);
    }

    #[test]
    fn un_servidor_atrasado_vale_cinco_y_uno_al_dia_vale_diez() {
        let observados = vec![servidor("A", "X", &["2026/12/07"]), servidor("B", "X", &["2026/12/01"])];
        let veredicto = informacion_actualizada(&observados, esperado());
        let servidores = &veredicto.dms[0].servidores;
        assert_eq!((servidores[0].al_dia, servidores[0].calificacion), (true, 10.0));
        assert_eq!((servidores[1].al_dia, servidores[1].calificacion), (false, 5.0));
    }
}
