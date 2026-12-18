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

/// Los últimos `cuantos` días hábiles que terminan en `hasta`, del más reciente al más antiguo. `hasta` cuenta siempre
/// (si la regla de movimiento lo dejó en domingo es porque hubo actividad); los demás domingos no son hábiles.
/// Ej.: con `hasta` = 14 de diciembre de 2026 (lunes) y 7 días: 14, 12, 11, 10, 9, 8 y 7 (el 13 es domingo).
pub fn ultimos_dias_habiles(hasta: NaiveDate, cuantos: usize) -> Vec<NaiveDate> {
    let mut dias = Vec::with_capacity(cuantos);
    let mut dia = hasta;
    while dias.len() < cuantos {
        if dia == hasta || dia.weekday() != Weekday::Sun {
            dias.push(dia);
        }
        dia = dia - Days::new(1);
    }
    dias
}

/// Desde cuándo se lee en los criterios de «información actualizada»: el día 1 del mes en curso. Los primeros días del mes
/// se incluye además lo necesario para ver el día hábil anterior y su ventana de 7 días hábiles, que pueden caer en el
/// mes pasado; del resto del mes en adelante es exactamente el día 1.
pub fn inicio_de_la_revision(hoy: NaiveDate) -> NaiveDate {
    let primero = hoy.with_day(1).unwrap_or(hoy);
    let esperada = dia_habil_anterior(hoy);
    let inicio_de_la_ventana = ultimos_dias_habiles(esperada, 7).into_iter().min().unwrap_or(esperada);
    primero.min(inicio_de_la_ventana).min(esperada)
}

/// Lee un `dia` (`2026/12/07`). `None` si no tiene ese formato.
pub fn leer_dia(texto: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(texto.trim(), FORMATO_DIA).ok()
}

/// Lee una fecha en formato ISO (`2026-12-07`) o con diagonal (`2026/12/07`).
/// `fecha-entrada-inventario` llega como ISO; el `dia` del cubo, con diagonal.
pub fn leer_fecha(texto: &str) -> Option<NaiveDate> {
    let texto = texto.trim();
    NaiveDate::parse_from_str(texto, "%Y-%m-%d")
        .or_else(|_| NaiveDate::parse_from_str(texto, FORMATO_DIA))
        .ok()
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
    fn los_ultimos_siete_dias_habiles_saltan_el_domingo() {
        // Hoy martes 15: la ventana termina el lunes 14 y el domingo 13 no cuenta (7 al 12 y 14).
        let dias = ultimos_dias_habiles(dia(2026, 12, 14), 7);
        let esperados: Vec<NaiveDate> = [14, 12, 11, 10, 9, 8, 7].iter().map(|d| dia(2026, 12, *d)).collect();
        assert_eq!(dias, esperados);
    }

    #[test]
    fn la_fecha_final_cuenta_aunque_sea_domingo() {
        let dias = ultimos_dias_habiles(dia(2026, 12, 13), 3);
        assert_eq!(dias, vec![dia(2026, 12, 13), dia(2026, 12, 12), dia(2026, 12, 11)]);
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
