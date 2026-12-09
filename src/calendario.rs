//! Fechas del criterio: hoy en México y día hábil anterior.

use chrono::{Datelike, Days, FixedOffset, NaiveDate, Utc, Weekday};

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
