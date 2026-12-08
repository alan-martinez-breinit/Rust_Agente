//! Calendario del criterio: hora de corte, zona de México, día hábil anterior
//! y formatos de fecha que espera el backend.
//!
//! Única responsabilidad: fechas. No habla con la red ni califica.

use chrono::{Datelike, Days, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, Utc, Weekday};

/// Hora de corte: solo cuentan las ejecuciones que terminaron antes de esta hora.
const HORA_DE_CORTE: u32 = 8;

/// Día de hoy en hora de México (UTC−6, sin horario de verano desde 2022).
pub(crate) fn hoy_en_mexico() -> NaiveDate {
    Utc::now().with_timezone(&zona_horaria_de_mexico()).date_naive()
}

/// Las 8:00 a.m. del día evaluado.
pub(crate) fn hora_de_corte(dia: NaiveDate) -> NaiveDateTime {
    NaiveDateTime::new(
        dia,
        NaiveTime::from_hms_opt(HORA_DE_CORTE, 0, 0)
            .expect("la hora de corte es una constante válida"),
    )
}

/// Día hábil anterior según la regla del backend:
/// - martes a sábado: el día anterior, de ley;
/// - lunes: domingo si hubo actividad, si no sábado, y si tampoco, viernes;
/// - domingo: sábado si hubo actividad, si no viernes.
pub(crate) fn calcular_dia_habil_anterior(
    hoy: NaiveDate,
    dias_con_actividad: &std::collections::BTreeSet<NaiveDate>,
) -> NaiveDate {
    match hoy.weekday() {
        Weekday::Mon => {
            for dias_atras in 1..=3 {
                let candidato = hoy - Days::new(dias_atras);
                if dias_con_actividad.contains(&candidato) {
                    return candidato;
                }
            }
            hoy - Days::new(3)
        }
        Weekday::Sun => {
            let sabado = hoy - Days::new(1);
            if dias_con_actividad.contains(&sabado) {
                sabado
            } else {
                hoy - Days::new(2)
            }
        }
        _ => hoy - Days::new(1),
    }
}

pub(crate) fn leer_momento(texto: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(texto.trim(), "%Y-%m-%d %H:%M:%S").ok()
}

pub(crate) fn fecha_de_carga(texto: &str) -> Option<NaiveDate> {
    let recortado = texto.trim();
    let dia = recortado.get(0..10)?;
    NaiveDate::parse_from_str(dia, "%Y-%m-%d").ok()
}

pub(crate) fn formatear_dia(dia: NaiveDate) -> String {
    dia.format("%Y-%m-%d").to_string()
}

pub(crate) fn formatear_momento(momento: NaiveDateTime) -> String {
    momento.format("%Y-%m-%d %H:%M:%S").to_string()
}

pub(crate) fn formatear_inicio_del_dia(dia: NaiveDate) -> String {
    format!("{}T00:00:00", formatear_dia(dia))
}

pub(crate) fn formatear_fin_del_dia(dia: NaiveDate) -> String {
    format!("{}T23:59:59", formatear_dia(dia))
}

fn zona_horaria_de_mexico() -> FixedOffset {
    FixedOffset::west_opt(6 * 60 * 60).expect("la zona de México es una constante válida")
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::collections::BTreeSet;

    fn dia(anio: i32, mes: u32, numero: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(anio, mes, numero).expect("fecha válida")
    }

    #[test]
    fn de_martes_a_sabado_usa_el_dia_anterior() {
        let hoy = dia(2026, 12, 8); // martes
        assert_eq!(
            calcular_dia_habil_anterior(hoy, &BTreeSet::new()),
            dia(2026, 12, 7)
        );
    }

    #[test]
    fn el_lunes_usa_el_domingo_cuando_hubo_actividad() {
        let hoy = dia(2026, 12, 7); // lunes
        let actividad = BTreeSet::from([dia(2026, 12, 6)]);
        assert_eq!(
            calcular_dia_habil_anterior(hoy, &actividad),
            dia(2026, 12, 6)
        );
    }

    #[test]
    fn el_lunes_usa_el_sabado_si_el_domingo_no_tuvo_actividad() {
        let hoy = dia(2026, 12, 7);
        let actividad = BTreeSet::from([dia(2026, 12, 5)]);
        assert_eq!(
            calcular_dia_habil_anterior(hoy, &actividad),
            dia(2026, 12, 5)
        );
    }

    #[test]
    fn el_lunes_cae_al_viernes_sin_actividad_del_fin_de_semana() {
        let hoy = dia(2026, 12, 7);
        assert_eq!(
            calcular_dia_habil_anterior(hoy, &BTreeSet::new()),
            dia(2026, 12, 4)
        );
    }

    #[test]
    fn lee_la_fecha_de_carga_con_hora() {
        assert_eq!(
            fecha_de_carga("2026-12-06 00:00:00"),
            Some(dia(2026, 12, 6))
        );
    }
}
