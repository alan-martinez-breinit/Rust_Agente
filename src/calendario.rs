//! Fechas del criterio: hoy en México y día hábil anterior.

use chrono::{Datelike, Days, FixedOffset, NaiveDate, Utc, Weekday};
use std::collections::BTreeSet;
use std::sync::OnceLock;

/// Formato del `dia` del cubo (`AAAA/MM/DD`).
const FORMATO_DIA: &str = "%Y/%m/%d";

/// Hoy en hora de México (UTC−6; sin horario de verano desde 2022).
pub fn hoy_en_mexico() -> NaiveDate {
    let zona = FixedOffset::west_opt(6 * 60 * 60).expect("zona horaria válida");
    Utc::now().with_timezone(&zona).date_naive()
}

/// Domingo de Pascua del año (algoritmo gregoriano anónimo); de él salen Jueves y Viernes Santo.
fn domingo_de_pascua(anio: i32) -> Option<NaiveDate> {
    let a = anio % 19;
    let (b, c) = (anio / 100, anio % 100);
    let h = (19 * a + b - b / 4 - (b - (b + 8) / 25 + 1) / 3 + 15) % 30;
    let l = (32 + 2 * (b % 4) + 2 * (c / 4) - h - c % 4) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let resto = h + l - 7 * m + 114;
    NaiveDate::from_ymd_opt(anio, (resto / 31) as u32, (resto % 31 + 1) as u32)
}

/// Los días festivos de México:
/// - Descanso obligatorio (art. 74 de la Ley Federal del Trabajo): 1 de enero, primer lunes de febrero, tercer lunes de
///   marzo, 1 de mayo, 16 de septiembre, tercer lunes de noviembre, 25 de diciembre y, cada seis años desde 2024, el
///   1 de octubre (cambio de gobierno).
/// - Los que se acostumbran aunque no sean obligatorios: Jueves y Viernes Santo, 5 de mayo, 2 de noviembre y 12, 24 y
///   31 de diciembre.
pub fn es_festivo(dia: NaiveDate) -> bool {
    let numero = dia.day();
    let lunes = dia.weekday() == Weekday::Mon;
    let semana_santa = domingo_de_pascua(dia.year())
        .is_some_and(|pascua| dia == pascua - Days::new(3) || dia == pascua - Days::new(2));
    semana_santa
        || match dia.month() {
            1 => numero == 1,
            2 => lunes && numero <= 7,
            3 => lunes && (15..=21).contains(&numero),
            5 => numero == 1 || numero == 5,
            9 => numero == 16,
            10 => numero == 1 && dia.year() >= 2024 && (dia.year() - 2024) % 6 == 0,
            11 => numero == 2 || (lunes && (15..=21).contains(&numero)),
            12 => matches!(numero, 12 | 24 | 25 | 31),
            _ => false,
        }
}

/// Las fechas de una lista como `2026-12-24,2027-03-25`. Lo que no sea una fecha se avisa y se ignora.
fn fechas_de_la_lista(lista: &str) -> BTreeSet<NaiveDate> {
    lista
        .split([',', ';'])
        .map(str::trim)
        .filter(|texto| !texto.is_empty())
        .filter_map(|texto| {
            let fecha = leer_fecha(texto);
            if fecha.is_none() {
                println!("Aviso: DIAS_FESTIVOS trae «{texto}», que no es una fecha AAAA-MM-DD; se ignora.");
            }
            fecha
        })
        .collect()
}

/// Los días no laborables propios (`DIAS_FESTIVOS` en el `.env`), además de los festivos de México.
fn festivos_propios() -> &'static BTreeSet<NaiveDate> {
    static PROPIOS: OnceLock<BTreeSet<NaiveDate>> = OnceLock::new();
    PROPIOS.get_or_init(|| fechas_de_la_lista(&std::env::var("DIAS_FESTIVOS").unwrap_or_default()))
}

/// Día hábil: de lunes a sábado, salvo los festivos.
pub fn es_habil(dia: NaiveDate) -> bool {
    dia.weekday() != Weekday::Sun && !es_festivo(dia) && !festivos_propios().contains(&dia)
}

/// Día hábil anterior: ayer, saltando domingos (las cargas corren de lunes a sábado) y festivos.
/// Lunes → sábado; domingo → sábado; 26 de diciembre → 23; resto → ayer.
pub fn dia_habil_anterior(hoy: NaiveDate) -> NaiveDate {
    let mut dia = hoy - Days::new(1);
    while !es_habil(dia) {
        dia = dia - Days::new(1);
    }
    dia
}

/// Los últimos `cuantos` días hábiles que terminan en `hasta`, del más reciente al más antiguo. `hasta` cuenta siempre
/// (si la regla de movimiento lo dejó en domingo es porque hubo actividad); los demás domingos y festivos no son hábiles.
/// Ej.: con `hasta` = 14 de diciembre de 2026 (lunes) y 7 días: 14, 11, 10, 9, 8, 7 y 5 (el 13 es domingo y el 12 es festivo).
pub fn ultimos_dias_habiles(hasta: NaiveDate, cuantos: usize) -> Vec<NaiveDate> {
    let mut dias = Vec::with_capacity(cuantos);
    let mut dia = hasta;
    while dias.len() < cuantos {
        if dia == hasta || es_habil(dia) {
            dias.push(dia);
        }
        dia = dia - Days::new(1);
    }
    dias
}

/// Último día del periodo que se evalúa: ayer. La información está cerrada al día anterior, así que lo de hoy no cuenta.
pub fn fin_del_periodo(hoy: NaiveDate) -> NaiveDate {
    hoy - Days::new(1)
}

/// Primer día del periodo que se evalúa: el día 1 del mes de ayer. El día 1 de cada mes es el día 1 del mes que acaba de
/// terminar: la evaluación del 1 de enero revisa del 1 al 31 de diciembre.
pub fn inicio_del_periodo(hoy: NaiveDate) -> NaiveDate {
    let fin = fin_del_periodo(hoy);
    fin.with_day(1).unwrap_or(fin)
}

/// El periodo que se evalúa (desde, hasta), los dos incluidos.
pub fn periodo_evaluado(hoy: NaiveDate) -> (NaiveDate, NaiveDate) {
    (inicio_del_periodo(hoy), fin_del_periodo(hoy))
}

/// Desde cuándo se lee en los criterios de «información actualizada»: el inicio del periodo que se evalúa. Los primeros
/// días del mes se incluye además lo necesario para ver el día hábil anterior y su ventana de 7 días hábiles, que pueden
/// caer en el mes pasado.
pub fn inicio_de_la_revision(hoy: NaiveDate) -> NaiveDate {
    let primero = inicio_del_periodo(hoy);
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
    fn los_festivos_de_mexico_no_son_habiles() {
        for festivo in [
            dia(2027, 1, 1),
            dia(2027, 2, 1),
            dia(2027, 3, 15),
            dia(2026, 4, 2), // Jueves Santo
            dia(2027, 3, 26), // Viernes Santo
            dia(2027, 5, 1),
            dia(2027, 5, 5),
            dia(2027, 9, 16),
            dia(2027, 11, 2),
            dia(2027, 11, 15),
            dia(2026, 12, 12),
            dia(2026, 12, 24),
            dia(2026, 12, 25),
            dia(2026, 12, 31),
            dia(2030, 10, 1),
        ] {
            assert!(es_festivo(festivo), "{festivo}");
        }
        for habil in [dia(2026, 10, 1), dia(2026, 12, 23), dia(2027, 2, 8), dia(2027, 3, 22), dia(2027, 5, 10)] {
            assert!(!es_festivo(habil), "{habil}");
        }
    }

    #[test]
    fn el_dia_habil_anterior_salta_los_festivos() {
        assert_eq!(dia_habil_anterior(dia(2026, 12, 26)), dia(2026, 12, 23)); // sábado tras Navidad → miércoles
        assert_eq!(dia_habil_anterior(dia(2027, 2, 2)), dia(2027, 1, 30)); // martes tras puente → sábado
        assert_eq!(
            ultimos_dias_habiles(dia(2026, 12, 28), 3),
            vec![dia(2026, 12, 28), dia(2026, 12, 26), dia(2026, 12, 23)]
        );
    }

    #[test]
    fn los_festivos_propios_se_leen_de_la_lista() {
        let fechas = fechas_de_la_lista(" 2026-12-24 ; 2027-03-25,no-es-fecha,");
        assert_eq!(fechas, BTreeSet::from([dia(2026, 12, 24), dia(2027, 3, 25)]));
    }

    #[test]
    fn el_domingo_no_es_dia_habil() {
        assert_eq!(dia_habil_anterior(dia(2026, 12, 7)), dia(2026, 12, 5)); // lunes → sábado
        assert_eq!(dia_habil_anterior(dia(2026, 12, 6)), dia(2026, 12, 5)); // domingo → sábado
    }

    #[test]
    fn los_ultimos_siete_dias_habiles_saltan_el_domingo() {
        // Hoy martes 15: la ventana termina el lunes 14; no cuentan el domingo 13 ni el 12 de diciembre (5, 7 al 11 y 14).
        let dias = ultimos_dias_habiles(dia(2026, 12, 14), 7);
        let esperados: Vec<NaiveDate> = [14, 11, 10, 9, 8, 7, 5].iter().map(|d| dia(2026, 12, *d)).collect();
        assert_eq!(dias, esperados);
    }

    #[test]
    fn la_fecha_final_cuenta_aunque_sea_domingo() {
        let dias = ultimos_dias_habiles(dia(2026, 12, 13), 3);
        assert_eq!(dias, vec![dia(2026, 12, 13), dia(2026, 12, 11), dia(2026, 12, 10)]);
    }

    #[test]
    fn el_periodo_es_del_dia_1_hasta_ayer() {
        assert_eq!(periodo_evaluado(dia(2026, 12, 30)), (dia(2026, 12, 1), dia(2026, 12, 29)));
        assert_eq!(periodo_evaluado(dia(2026, 12, 2)), (dia(2026, 12, 1), dia(2026, 12, 1)));
    }

    #[test]
    fn el_dia_1_se_evalua_el_mes_que_termino_completo() {
        assert_eq!(periodo_evaluado(dia(2027, 1, 1)), (dia(2026, 12, 1), dia(2026, 12, 31)));
        assert_eq!(periodo_evaluado(dia(2027, 3, 1)), (dia(2027, 2, 1), dia(2027, 2, 28)));
        assert_eq!(inicio_de_la_revision(dia(2027, 1, 1)), dia(2026, 12, 1));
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
        candidato = dia_habil_anterior(candidato);
        if dias_con_movimiento.contains(&candidato) {
            return candidato;
        }
    }
    fecha_esperada
}
