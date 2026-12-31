//! Criterio «Información actualizada» del cubo «CxC» (skill `CxC/1-informacion-actualizada`).
//!
//! Se mide con la dimensión **Fecha** del cubo (`fecha`, valores `AAAA-MM-DD`) y, a diferencia de lo que dice la skill (la
//! fecha de carga de eBavel), sale de Artus con las credenciales del cliente. Agrupa por servidor (Company) y la Fecha más
//! reciente debe llegar al **día hábil anterior** (o después). Por servidor, todo o nada:
//! - Su Fecha más reciente llega a la fecha esperada: **10**.
//! - No llega: **5**, y la nota dice cuál es su última Fecha.
//!
//! La fecha esperada es el día hábil anterior, con la regla de lunes de los demás cubos: si hoy es lunes se espera el
//! domingo, el sábado o el viernes, el primero de ellos que tenga movimiento en las Fechas del cubo
//! (`calendario::ajustar_fecha_esperada_por_movimiento`). Las Fechas posteriores a hoy no cuentan. El DMS promedia a sus
//! servidores y el cubo a sus DMS. Un servidor sin filas en el mes queda sin nota (lo completa
//! `salida::completar_servidores_sin_registros`).
//!
//! Reutiliza los tipos de `informacion_fin_op` (el JSON sale igual). Esta parte califica filas ya leídas; `leer` es la
//! única que va a Artus.

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use reqwest::Client;

use crate::calendario::{ajustar_fecha_esperada_por_movimiento, formato_dia, leer_fecha};
use crate::informacion_fin_op::{CALIFICACION_MAL, CALIFICACION_OK, Veredicto, VeredictoDeDms, VeredictoDeServidor};
use crate::objetivo_autos::homologacion::{dms_de_servidor, promedio};

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Se usa la dimensión Fecha del cubo, agrupada por servidor (Company): su Fecha más reciente debe llegar al día hábil anterior (el lunes se espera el domingo, el sábado o el viernes, el primero con movimiento). Por servidor: 10 si llega y 5 si no, y la nota dice cuál es su última Fecha. Las Fechas posteriores a hoy no cuentan. El DMS y el cubo promedian. Un servidor sin filas en el mes no se califica.";

/// Una fila de la lectura: servidor y su Fecha tal como la da Artus.
#[derive(Debug, Clone)]
pub struct FilaDeFecha {
    pub servidor: String,
    pub fecha: String,
}

/// Lee de Artus el servidor y la Fecha de cada fila del periodo. Devuelve también si la lectura quedó completa.
#[allow(clippy::too_many_arguments)]
pub async fn leer(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    indicador: &str,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<FilaDeFecha>, bool), String> {
    let lectura = crate::lectura::leer_completa_con_indicador(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        indicador,
        &[dimension_de_servidor, crate::artus::DIMENSION_DE_FECHA_DE_CXC],
        desde,
        hasta,
    )
    .await?;
    let filas = lectura
        .filas
        .iter()
        .filter_map(|fila| {
            Some(FilaDeFecha { servidor: fila.valores.first()?.clone()?, fecha: fila.valores.get(1)?.clone()? })
        })
        .collect();
    Ok((filas, lectura.completa))
}

/// La fecha que se espera: el día hábil anterior de calendario, ajustado con las Fechas que de verdad hay en el cubo.
pub fn fecha_esperada_efectiva(filas: &[FilaDeFecha], hoy: NaiveDate, fecha_esperada: NaiveDate) -> NaiveDate {
    let con_movimiento: BTreeSet<NaiveDate> =
        filas.iter().filter_map(|fila| leer_fecha(&fila.fecha)).filter(|fecha| *fecha <= hoy).collect();
    ajustar_fecha_esperada_por_movimiento(fecha_esperada, hoy, &con_movimiento)
}

/// Califica «Información actualizada» por servidor, DMS y cubo. `fecha_esperada` ya viene ajustada.
pub fn informacion_actualizada(
    filas: &[FilaDeFecha],
    dms_de: &BTreeMap<String, String>,
    fecha_esperada: NaiveDate,
    hoy: NaiveDate,
) -> Veredicto {
    // servidor -> fecha -> filas
    let mut mapa: BTreeMap<String, BTreeMap<NaiveDate, i64>> = BTreeMap::new();
    for fila in filas {
        let fechas = mapa.entry(fila.servidor.clone()).or_default();
        if let Some(fecha) = leer_fecha(&fila.fecha).filter(|fecha| *fecha <= hoy) {
            *fechas.entry(fecha).or_insert(0) += 1;
        }
    }

    let mut por_dms: BTreeMap<String, Vec<VeredictoDeServidor>> = BTreeMap::new();
    for (servidor, fechas) in mapa {
        por_dms
            .entry(dms_de_servidor(dms_de, &servidor))
            .or_default()
            .push(calificar_servidor(servidor, &fechas, fecha_esperada));
    }
    let dms: Vec<VeredictoDeDms> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let notas: Vec<f64> = servidores.iter().map(|servidor| servidor.calificacion).collect();
            VeredictoDeDms { dms: nombre, calificacion: Some(promedio(&notas)), servidores }
        })
        .collect();

    let notas_de_dms: Vec<f64> = dms.iter().filter_map(|d| d.calificacion).collect();
    if notas_de_dms.is_empty() {
        return Veredicto {
            calificacion: None,
            dms,
            motivo: "Sin servidores con filas en el periodo: no hay Fecha que evaluar.".to_string(),
            fecha_requerida: fecha_esperada,
        };
    }
    let motivo = motivo_del_cubo(&dms, fecha_esperada);
    Veredicto { calificacion: Some(promedio(&notas_de_dms)), dms, motivo, fecha_requerida: fecha_esperada }
}

fn calificar_servidor(
    servidor: String,
    fechas: &BTreeMap<NaiveDate, i64>,
    fecha_esperada: NaiveDate,
) -> VeredictoDeServidor {
    match fechas.iter().next_back() {
        Some((ultima, filas)) if *ultima >= fecha_esperada => VeredictoDeServidor {
            servidor,
            ultimo_dia: Some(*ultima),
            al_dia: true,
            calificacion: CALIFICACION_OK,
            filas: *filas,
            nota: format!(
                "Su Fecha más reciente es la del {}: llega al día hábil anterior ({}), así que vale 10.",
                formato_dia(*ultima),
                formato_dia(fecha_esperada)
            ),
        },
        Some((ultima, filas)) => VeredictoDeServidor {
            servidor,
            ultimo_dia: Some(*ultima),
            al_dia: false,
            calificacion: CALIFICACION_MAL,
            filas: *filas,
            nota: format!(
                "Su Fecha más reciente es la del {} y no llega al día hábil anterior ({}), así que vale 5.",
                formato_dia(*ultima),
                formato_dia(fecha_esperada)
            ),
        },
        None => VeredictoDeServidor {
            servidor,
            ultimo_dia: None,
            al_dia: false,
            calificacion: CALIFICACION_MAL,
            filas: 0,
            nota: format!("No tiene una Fecha válida hasta hoy; debía llegar al día hábil anterior ({}).", formato_dia(fecha_esperada)),
        },
    }
}

fn motivo_del_cubo(dms: &[VeredictoDeDms], fecha_esperada: NaiveDate) -> String {
    let servidores: Vec<&VeredictoDeServidor> = dms.iter().flat_map(|d| d.servidores.iter()).collect();
    let al_dia = servidores.iter().filter(|s| s.al_dia).count();
    let atrasados: Vec<&str> = servidores.iter().filter(|s| !s.al_dia).map(|s| s.servidor.as_str()).collect();
    if atrasados.is_empty() {
        format!("Los {al_dia} servidores llegan al día hábil anterior ({}).", formato_dia(fecha_esperada))
    } else {
        format!(
            "{al_dia} de {} servidores llegan al día hábil anterior ({}). Sin llegar: {}.",
            servidores.len(),
            formato_dia(fecha_esperada),
            atrasados.join(", ")
        )
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn dia(anio: i32, mes: u32, numero: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(anio, mes, numero).expect("fecha válida")
    }

    fn fila(servidor: &str, fecha: &str) -> FilaDeFecha {
        FilaDeFecha { servidor: servidor.to_string(), fecha: fecha.to_string() }
    }

    fn dms_de() -> BTreeMap<String, String> {
        [("Norte", "SIA"), ("Sur", "SIA"), ("Centro", "QUITER")]
            .iter()
            .map(|(servidor, dms)| (servidor.to_string(), dms.to_string()))
            .collect()
    }

    #[test]
    fn llegar_al_dia_habil_anterior_vale_diez() {
        // Hoy jueves 17: se espera el miércoles 16.
        let hoy = dia(2026, 12, 17);
        let veredicto = informacion_actualizada(&[fila("Norte", "2026-12-16")], &dms_de(), dia(2026, 12, 16), hoy);
        assert_eq!(veredicto.calificacion, Some(10.0));
        assert!(veredicto.dms[0].servidores[0].al_dia);
    }

    #[test]
    fn una_fecha_de_hoy_tambien_llega() {
        let hoy = dia(2026, 12, 17);
        let veredicto = informacion_actualizada(&[fila("Norte", "2026-12-17")], &dms_de(), dia(2026, 12, 16), hoy);
        assert_eq!(veredicto.calificacion, Some(10.0));
    }

    #[test]
    fn no_llegar_vale_cinco_y_la_nota_dice_la_ultima_fecha() {
        let hoy = dia(2026, 12, 17);
        let filas = [fila("Norte", "2026-12-10"), fila("Norte", "2026-12-14")];
        let veredicto = informacion_actualizada(&filas, &dms_de(), dia(2026, 12, 16), hoy);
        let servidor = &veredicto.dms[0].servidores[0];
        assert_eq!(servidor.calificacion, 5.0);
        assert_eq!(servidor.ultimo_dia, Some(dia(2026, 12, 14)));
        assert!(servidor.nota.contains("2026/12/14"), "{}", servidor.nota);
    }

    #[test]
    fn las_fechas_posteriores_a_hoy_no_cuentan() {
        let hoy = dia(2026, 12, 17);
        let filas = [fila("Norte", "2027-01-15"), fila("Norte", "2026-12-14")];
        let veredicto = informacion_actualizada(&filas, &dms_de(), dia(2026, 12, 16), hoy);
        assert_eq!(veredicto.dms[0].servidores[0].calificacion, 5.0);
    }

    #[test]
    fn el_dms_y_el_cubo_promedian() {
        let hoy = dia(2026, 12, 17);
        let filas = [fila("Norte", "2026-12-16"), fila("Sur", "2026-12-01"), fila("Centro", "2026-12-16")];
        let veredicto = informacion_actualizada(&filas, &dms_de(), dia(2026, 12, 16), hoy);
        let sia = veredicto.dms.iter().find(|d| d.dms == "SIA").expect("SIA");
        assert_eq!(sia.calificacion, Some(7.5));
        assert_eq!(veredicto.calificacion, Some(8.75));
        assert!(veredicto.motivo.contains("Sur"));
    }

    #[test]
    fn el_lunes_se_espera_el_ultimo_dia_con_movimiento() {
        // Hoy lunes 14: sin Fechas del domingo 13 pero sí del sábado 12, se espera el sábado.
        let hoy = dia(2026, 12, 14);
        let filas = [fila("Norte", "2026-12-12"), fila("Sur", "2026-12-11")];
        let esperada = fecha_esperada_efectiva(&filas, hoy, dia(2026, 12, 12));
        assert_eq!(esperada, dia(2026, 12, 12));
        let veredicto = informacion_actualizada(&filas, &dms_de(), esperada, hoy);
        let norte = veredicto.dms.iter().flat_map(|d| d.servidores.iter()).find(|s| s.servidor == "Norte").expect("Norte");
        assert_eq!(norte.calificacion, 10.0);
    }

    #[test]
    fn sin_filas_no_hay_calificacion() {
        let veredicto = informacion_actualizada(&[], &dms_de(), dia(2026, 12, 16), dia(2026, 12, 17));
        assert_eq!(veredicto.calificacion, None);
    }
}
