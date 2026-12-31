//! Rúbrica del cubo «Venta Autos». Criterio 1: información actualizada.
//!
//! Todo o nada por criterio, sobre el indicador de unidades vendidas netas, por servidor (Company):
//! - Servidor: 10 si su `dia` más reciente con unidades llega al día hábil anterior (o después),
//!   5 si no (o si no trae un día válido).
//! - Servidor sin información en la ventana de revisión: no se califica (sin nota) y no cuenta;
//!   su nota dice cuál fue su última fecha de información.
//! - DMS: promedio de sus servidores con nota (informativo).
//! - Cubo: 10 solo si TODOS los servidores con nota llegan al día hábil anterior; con uno que no llega, vale 5.
//!
//! Sin servidores con nota, el cubo vale 0. Esta parte es pura: no hace red ni lee
//! archivos, solo califica datos ya obtenidos.

use std::collections::BTreeMap;

use chrono::NaiveDate;

use crate::calendario::{formato_dia, leer_dia};

/// Calificación máxima de un servidor, de un DMS y del cubo.
#[allow(dead_code)]
pub const CALIFICACION_MAXIMA: f64 = 10.0;
/// Calificación de un servidor que no llega al día hábil anterior (o que no trae un día válido).
pub const CALIFICACION_MINIMA: f64 = 5.0;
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

/// Un servidor del DMS sin información en la ventana de revisión. No se califica; se anota su última fecha.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SinInformacion {
    pub servidor: String,
    pub dms: String,
    /// Último día con unidades que se encontró antes de la ventana, si lo hubo.
    pub ultimo_dia: Option<NaiveDate>,
}

/// Veredicto de un servidor.
#[derive(Debug, Clone)]
pub struct VeredictoDeServidor {
    pub servidor: String,
    pub ultimo_dia: Option<NaiveDate>,
    pub al_dia: bool,
    /// 10 si está al día, 5 si no. `None` si no tuvo información en la ventana (no se califica).
    pub calificacion: Option<f64>,
    /// Unidades con fecha considerada (las de la ventana).
    pub filas_evaluadas: i64,
    /// Por qué sacó su calificación (o, sin calificación, su última fecha de información).
    pub nota: Option<String>,
}

/// Veredicto de un DMS: promedio de sus servidores con nota. `None` si ninguno tiene nota.
#[derive(Debug, Clone)]
pub struct VeredictoDeDms {
    pub dms: String,
    pub calificacion: Option<f64>,
    pub servidores: Vec<VeredictoDeServidor>,
}

/// Resultado del criterio para un cliente: 10 o 5, todo o nada.
#[derive(Debug, Clone)]
pub struct Veredicto {
    pub calificacion: f64,
    pub dms: Vec<VeredictoDeDms>,
    pub motivo: String,
}

/// Califica «información actualizada» por servidor, DMS y cubo, sin servidores sin información.
pub fn informacion_actualizada(observados: &[ServidorObservado], fecha_esperada: NaiveDate) -> Veredicto {
    informacion_actualizada_con_sin_informacion(observados, &[], fecha_esperada)
}

/// Igual que [`informacion_actualizada`], y además anota los servidores del DMS sin información en la ventana.
pub fn informacion_actualizada_con_sin_informacion(
    observados: &[ServidorObservado],
    sin_informacion: &[SinInformacion],
    fecha_esperada: NaiveDate,
) -> Veredicto {
    let mut por_dms: BTreeMap<String, Vec<VeredictoDeServidor>> = BTreeMap::new();
    for observado in observados {
        let ultimo_dia = observado.dias.iter().filter_map(|dia| leer_dia(dia)).max();
        let al_dia = ultimo_dia.is_some_and(|dia| dia >= fecha_esperada);
        por_dms
            .entry(observado.dms.clone())
            .or_default()
            .push(VeredictoDeServidor {
                servidor: observado.servidor.clone(),
                ultimo_dia,
                al_dia,
                calificacion: Some(if al_dia { CALIFICACION_MAXIMA } else { CALIFICACION_ATRASADO }),
                filas_evaluadas: observado.unidades,
                nota: Some(nota_del_servidor(ultimo_dia, fecha_esperada)),
            });
    }
    for faltante in sin_informacion {
        por_dms
            .entry(faltante.dms.clone())
            .or_default()
            .push(VeredictoDeServidor {
                servidor: faltante.servidor.clone(),
                ultimo_dia: faltante.ultimo_dia,
                al_dia: false,
                calificacion: None,
                filas_evaluadas: 0,
                nota: Some(nota_sin_informacion(faltante.ultimo_dia)),
            });
    }

    let dms: Vec<VeredictoDeDms> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let calificaciones: Vec<f64> = servidores.iter().filter_map(|s| s.calificacion).collect();
            VeredictoDeDms {
                dms: nombre,
                calificacion: promedio_opcional(&calificaciones),
                servidores,
            }
        })
        .collect();

    let hay_con_nota = dms.iter().flat_map(|d| d.servidores.iter()).any(|s| s.calificacion.is_some());
    if !hay_con_nota {
        return Veredicto {
            calificacion: 0.0,
            dms,
            motivo: "Sin servidores con unidades vendidas en la ventana.".to_string(),
        };
    }

    let (calificacion, motivo) = {
        let con_nota: Vec<&VeredictoDeServidor> = dms
            .iter()
            .flat_map(|d| d.servidores.iter())
            .filter(|s| s.calificacion.is_some())
            .collect();
        let sin_nota = dms
            .iter()
            .flat_map(|d| d.servidores.iter())
            .filter(|s| s.calificacion.is_none())
            .count();
        // Todo o nada: si un servidor con nota no llega al día hábil anterior, el criterio entero vale 5.
        let calificacion = if con_nota.iter().all(|s| s.al_dia) { CALIFICACION_MAXIMA } else { CALIFICACION_MINIMA };
        let atrasados: Vec<&str> = con_nota
            .iter()
            .filter(|s| !s.al_dia)
            .map(|s| s.servidor.as_str())
            .collect();
        let total = con_nota.len();
        let mut motivo = if atrasados.is_empty() {
            format!("Los {total} servidores llegan al día hábil anterior ({}).", formato_dia(fecha_esperada))
        } else {
            format!(
                "{} de {total} servidores no llegan al día hábil anterior ({}): {}. Con uno que no llega, el criterio vale 5.",
                atrasados.len(),
                formato_dia(fecha_esperada),
                atrasados.join(", ")
            )
        };
        if sin_nota > 0 {
            motivo.push_str(&format!(" {sin_nota} servidor(es) sin información en la ventana no se califican."));
        }
        (calificacion, motivo)
    };

    Veredicto { calificacion, dms, motivo }
}

/// Por qué un servidor calificado sacó su nota.
fn nota_del_servidor(ultimo_dia: Option<NaiveDate>, fecha_esperada: NaiveDate) -> String {
    let esperada = formato_dia(fecha_esperada);
    match ultimo_dia {
        Some(dia) if dia >= fecha_esperada => format!(
            "Su último día con unidades vendidas es {} y llega a la fecha esperada ({esperada}), así que vale 10.",
            formato_dia(dia)
        ),
        Some(dia) => format!(
            "Su último día con unidades vendidas es {} y no llega a la fecha esperada ({esperada}), así que vale 5.",
            formato_dia(dia)
        ),
        None => format!("No trae ningún día válido con unidades vendidas (debía llegar al {esperada}), así que vale 5."),
    }
}

/// Nota de un servidor sin información en la ventana: no se califica y se anota su última fecha.
fn nota_sin_informacion(ultimo_dia: Option<NaiveDate>) -> String {
    match ultimo_dia {
        Some(dia) => format!(
            "Sin información en la ventana de revisión: no se califica. Su última fecha de información es {}.",
            formato_dia(dia)
        ),
        None => "Sin información en el mes en curso: no se califica.".to_string(),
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

/// Como [`promedio`], pero `None` si no hay valores (un DMS sin nota no tiene calificación).
fn promedio_opcional(valores: &[f64]) -> Option<f64> {
    if valores.is_empty() {
        None
    } else {
        Some(promedio(valores))
    }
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
    fn el_dms_es_el_promedio_de_sus_servidores_pero_el_cubo_vale_cero() {
        // DMS BPRO: 10 y 0 => 5. El criterio vale 0 porque un servidor no llega al día.
        let observados = vec![
            servidor("A", "BPRO", &["2026/12/07"]),
            servidor("B", "BPRO", &["2026/12/01"]),
        ];
        let veredicto = informacion_actualizada(&observados, esperado());
        assert_eq!(veredicto.dms[0].calificacion, Some(7.5));
        assert_eq!(veredicto.calificacion, 5.0);
    }

    #[test]
    fn un_servidor_atrasado_en_cualquier_dms_hace_valer_cero_al_cubo() {
        // BPRO: [10] => 10. TXT: [0, 0] => 0. Con servidores atrasados el cubo vale 0, no un promedio.
        let observados = vec![
            servidor("A", "BPRO", &["2026/12/07"]),
            servidor("B", "TXT", &["2026/12/01"]),
            servidor("C", "TXT", &["2026/11/30"]),
        ];
        let veredicto = informacion_actualizada(&observados, esperado());
        assert_eq!(veredicto.dms.len(), 2);
        assert_eq!(veredicto.dms[0].calificacion, Some(10.0));
        assert_eq!(veredicto.calificacion, 5.0);
    }

    #[test]
    fn el_cubo_vale_diez_solo_si_todos_los_servidores_de_todos_los_dms_llegan() {
        let observados = vec![
            servidor("A", "BPRO", &["2026/12/07"]),
            servidor("B", "TXT", &["2026/12/07"]),
            servidor("C", "TXT", &["2026/12/04", "2026/12/07"]),
        ];
        assert_eq!(informacion_actualizada(&observados, esperado()).calificacion, 10.0);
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
    fn un_servidor_sin_fecha_valida_hace_valer_minimo_al_criterio() {
        let observados = vec![servidor("A", "X", &["2026/12/07"]), servidor("B", "X", &["basura"])];
        let veredicto = informacion_actualizada(&observados, esperado());
        assert_eq!(veredicto.dms[0].servidores[1].calificacion, Some(5.0));
        assert_eq!(veredicto.calificacion, 5.0);
    }

    #[test]
    fn un_servidor_atrasado_vale_cero_y_uno_al_dia_vale_diez() {
        let observados = vec![servidor("A", "X", &["2026/12/07"]), servidor("B", "X", &["2026/12/01"])];
        let veredicto = informacion_actualizada(&observados, esperado());
        let servidores = &veredicto.dms[0].servidores;
        assert_eq!((servidores[0].al_dia, servidores[0].calificacion), (true, Some(10.0)));
        assert_eq!((servidores[1].al_dia, servidores[1].calificacion), (false, Some(5.0)));
        assert_eq!(veredicto.calificacion, 5.0);
    }

    #[test]
    fn un_dms_con_tres_servidores_al_dia_de_cuatro_no_salva_al_criterio() {
        // DMS con 10, 10, 10, 5(min) => 8.75. El criterio vale 5 (mínimo) porque D no llega al día.
        let observados = vec![
            servidor("A", "X", &["2026/12/07"]),
            servidor("B", "X", &["2026/12/07"]),
            servidor("C", "X", &["2026/12/07"]),
            servidor("D", "X", &["2026/12/04"]),
        ];
        let veredicto = informacion_actualizada(&observados, esperado());
        assert_eq!(veredicto.dms[0].calificacion, Some(8.75));
        assert_eq!(veredicto.calificacion, 5.0);
    }

    #[test]
    fn un_servidor_sin_informacion_no_se_califica_pero_anota_su_ultima_fecha() {
        let observados = vec![servidor("A", "X", &["2026/12/07"])];
        let sin_info = vec![SinInformacion {
            servidor: "B".to_string(),
            dms: "X".to_string(),
            ultimo_dia: Some(dia(2026, 11, 20)),
        }];
        let veredicto = informacion_actualizada_con_sin_informacion(&observados, &sin_info, esperado());
        // Solo A cuenta y está al día: el criterio vale 10. B no se califica.
        assert_eq!(veredicto.calificacion, 10.0);
        let b = &veredicto.dms[0].servidores[1];
        assert_eq!(b.servidor, "B");
        assert_eq!(b.calificacion, None);
        assert!(b.nota.as_deref().unwrap_or("").contains("2026/11/20"), "nota: {:?}", b.nota);
        assert_eq!(veredicto.dms[0].calificacion, Some(10.0));
    }

    #[test]
    fn un_servidor_sin_informacion_en_el_ultimo_anio_lo_dice_en_su_nota() {
        let sin_info = vec![SinInformacion {
            servidor: "B".to_string(),
            dms: "X".to_string(),
            ultimo_dia: None,
        }];
        let veredicto = informacion_actualizada_con_sin_informacion(&[], &sin_info, esperado());
        assert_eq!(veredicto.calificacion, 0.0);
        let b = &veredicto.dms[0].servidores[0];
        assert_eq!(b.calificacion, None);
        assert!(b.nota.as_deref().unwrap_or("").contains("mes en curso"), "nota: {:?}", b.nota);
    }
}
