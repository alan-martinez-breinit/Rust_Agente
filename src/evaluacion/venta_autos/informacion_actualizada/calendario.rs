//! Calendario del criterio: hoy en México, día hábil anterior y formatos de
//! fecha del cubo (`AAAA/MM/DD`, el `date_key`) y de la API (`AAAA-MM-DD`).
//!
//! Única responsabilidad: fechas. No habla con la red ni califica.

use chrono::{Datelike, Days, FixedOffset, NaiveDate, NaiveDateTime, Utc, Weekday};

/// Formato del `date_key`: el valor que trae la dimensión `dia` del cubo.
const FORMATO_DEL_DATE_KEY: &str = "%Y/%m/%d";
/// Formato ISO que acepta `period.start` / `period.end` en `query.php`.
const FORMATO_ISO: &str = "%Y-%m-%d";
/// Formato de fecha y hora que devuelve el backend.
const FORMATO_FECHA_HORA: &str = "%Y-%m-%d %H:%M:%S";

/// Día de hoy en hora de México (UTC−6, sin horario de verano desde 2022).
pub(crate) fn hoy_en_mexico() -> NaiveDate {
    Utc::now()
        .with_timezone(&zona_horaria_de_mexico())
        .date_naive()
}

/// Día hábil anterior: el día de ayer, saltando el domingo porque las cargas
/// corren de lunes a sábado. Lunes → sábado, domingo → sábado, resto → ayer.
pub(crate) fn dia_habil_anterior(hoy: NaiveDate) -> NaiveDate {
    let ayer = hoy - Days::new(1);
    if ayer.weekday() == Weekday::Sun {
        ayer - Days::new(1)
    } else {
        ayer
    }
}

/// Lee un `date_key` del cubo (`2026/12/07`).
pub(crate) fn leer_date_key(texto: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(texto.trim(), FORMATO_DEL_DATE_KEY).ok()
}

/// Escribe un `date_key` con el mismo formato que devuelve el cubo.
pub(crate) fn formatear_date_key(dia: NaiveDate) -> String {
    dia.format(FORMATO_DEL_DATE_KEY).to_string()
}

/// Escribe una fecha en ISO, formato del periodo de la consulta.
pub(crate) fn formatear_dia(dia: NaiveDate) -> String {
    dia.format(FORMATO_ISO).to_string()
}

/// Lee una fecha y hora del backend (`2026-12-08 04:10:32`).
pub(crate) fn leer_date_key_hora(texto: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(texto.trim(), FORMATO_FECHA_HORA).ok()
}

fn zona_horaria_de_mexico() -> FixedOffset {
    FixedOffset::west_opt(6 * 60 * 60).expect("la zona de México es una constante válida")
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn dia(anio: i32, mes: u32, numero: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(anio, mes, numero).expect("fecha válida")
    }

    #[test]
    fn de_martes_a_sabado_usa_el_dia_anterior() {
        // martes → lunes
        assert_eq!(dia_habil_anterior(dia(2026, 12, 8)), dia(2026, 12, 7));
        // sábado → viernes
        assert_eq!(dia_habil_anterior(dia(2026, 12, 5)), dia(2026, 12, 4));
    }

    #[test]
    fn el_domingo_no_es_dia_habil() {
        // lunes → sábado
        assert_eq!(dia_habil_anterior(dia(2026, 12, 7)), dia(2026, 12, 5));
        // domingo → sábado
        assert_eq!(dia_habil_anterior(dia(2026, 12, 6)), dia(2026, 12, 5));
    }

    #[test]
    fn lee_y_escribe_el_date_key_del_cubo() {
        let leido = leer_date_key("2026/12/07").expect("date_key válido");
        assert_eq!(leido, dia(2026, 12, 7));
        assert_eq!(formatear_date_key(leido), "2026/12/07");
        assert_eq!(formatear_dia(leido), "2026-12-07");
    }

    #[test]
    fn rechaza_un_date_key_con_otro_formato() {
        assert!(leer_date_key("2026-12-07").is_none());
        assert!(leer_date_key("sin fecha").is_none());
    }
}
