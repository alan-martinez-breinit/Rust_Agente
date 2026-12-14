//! Fechas del criterio: hoy en México y día hábil anterior.

use chrono::{Datelike, Days, FixedOffset, NaiveDate, Utc, Weekday};
use std::collections::BTreeSet;

/// Formato del `dia` del cubo (`AAAA/MM/DD`).
const FORMATO_DIA: &str = "%Y/%m/%d";

/// Hoy en hora de México (UTC−6; sin horario de verano desde 2022).
pub fn hoy_en_mexico() -> NaiveDate {
    let zona = FixedOffset::west_opt(6 * 60 * 60).expect("zona horaria válida");
    Utc::now().with_timezone(&zona).date_naive()
}

/// Día hábil anterior: ayer, saltando el domingo (las cargas corren de lunes a sábado).
/// Lunes → sábado; domingo → sábado; resto → ayer.
pub fn dia_habil_anterior(hoy: NaiveDate) -> NaiveDate {
    let ayer = hoy - Days::new(1);
    if ayer.weekday() == Weekday::Sun {
        ayer - Days::new(1)
    } else {
        ayer
    }
}

/// Lee un `dia` (`2026/12/07`). `None` si no tiene ese formato.
pub fn leer_dia(texto: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(texto.trim(), FORMATO_DIA).ok()
}

/// Fecha en formato ISO (`2026-12-07`), el que espera `period.start` / `period.end`.
pub fn formato_iso(dia: NaiveDate) -> String {
    dia.format("%Y-%m-%d").to_string()
}

/// Formato del `dia`, para mostrar fechas esperadas.
pub fn formato_dia(dia: NaiveDate) -> String {
    dia.format(FORMATO_DIA).to_string()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn dia(anio: i32, mes: u32, numero: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(anio, mes, numero).expect("fecha válida")
    }

    #[test]
    fn de_martes_a_sabado_el_dia_anterior() {
        assert_eq!(dia_habil_anterior(dia(2026, 12, 8)), dia(2026, 12, 7)); // martes → lunes
        assert_eq!(dia_habil_anterior(dia(2026, 12, 5)), dia(2026, 12, 4)); // sábado → viernes
    }

    #[test]
    fn el_domingo_no_es_dia_habil() {
        assert_eq!(dia_habil_anterior(dia(2026, 12, 7)), dia(2026, 12, 5)); // lunes → sábado
        assert_eq!(dia_habil_anterior(dia(2026, 12, 6)), dia(2026, 12, 5)); // domingo → sábado
    }

    #[test]
    fn lee_el_dia_del_cubo() {
        assert_eq!(leer_dia("2026/12/07"), Some(dia(2026, 12, 7)));
        assert_eq!(leer_dia("2026-12-07"), None);
        assert_eq!(leer_dia("sin fecha"), None);
    }
}


/// Ajusta la fecha esperada de "información actualizada" según movimiento real (regla fin de semana).
///
/// Regla (cuando hoy es lunes):
/// - Si domingo tuvo movimiento => fecha esperada = domingo.
/// - Si domingo no tuvo movimiento pero sábado sí => fecha esperada = sábado.
/// - Si domingo y sábado no tuvieron movimiento pero viernes sí => fecha esperada = viernes.
/// - En otro caso, se conserva la fecha esperada de calendario.
pub fn ajustar_fecha_esperada_por_movimiento(
    fecha_esperada: NaiveDate,
    hoy: NaiveDate,
    dias_con_movimiento: &BTreeSet<NaiveDate>,
) -> NaiveDate {
    // Caso explícito lunes (regla de negocio).
    if hoy.weekday() == Weekday::Mon {
        let domingo = hoy - Days::new(1);
        let sabado = hoy - Days::new(2);
        let viernes = hoy - Days::new(3);
        if dias_con_movimiento.contains(&domingo) {
            return domingo;
        }
        if dias_con_movimiento.contains(&sabado) {
            return sabado;
        }
        if dias_con_movimiento.contains(&viernes) {
            return viernes;
        }
        return fecha_esperada;
    }

    // Caso general: si el día esperado no tuvo movimiento (inhábil/sin registros),
    // retroceder a un día previo con movimiento. Si hubo registros, no ajustar.
    if dias_con_movimiento.contains(&fecha_esperada) {
        return fecha_esperada;
    }
    let mut candidato = fecha_esperada;
    for _ in 0..3 {
        candidato = candidato - Days::new(1);
        if candidato.weekday() == Weekday::Sun {
            candidato = candidato - Days::new(1);
        }
        if dias_con_movimiento.contains(&candidato) {
            return candidato;
        }
    }
    fecha_esperada
}
