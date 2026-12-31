//! «Información actualizada» de Objetivos Autos, Objetivos Servicio y Lealtad Predictivo, sobre **FechaFinOP**
//! (`fec-finop`, la dimensión del propio cubo en Artus).
//!
//! A diferencia de Inventario Autos, aquí no hay escalones ni se acepta el día hábil anterior: la FechaFinOP del servidor
//! tiene que ser **forzosamente la del día actual** (hoy; el domingo no corre ninguna carga, así que ese día se espera la
//! del sábado). Por servidor, todo o nada:
//! - Tiene una FechaFinOP igual a esa fecha: **10**.
//! - No la tiene: **5**, y la nota dice cuál es su última FechaFinOP.
//!
//! Las fechas posteriores a hoy (cierres de mes, cargas a futuro) no cuentan. El DMS promedia a sus servidores y el cubo a
//! sus DMS. Un servidor sin filas en el mes en curso queda sin nota (lo completa `salida::completar_servidores_sin_registros`).
//!
//! Se lee desde el **día 1 del mes de ayer hasta hoy**: el día 1 de cada mes incluye el mes que terminó, así que los
//! servidores que aún no cargan ese día se califican con su última FechaFinOP en vez de desaparecer.
//!
//! Los servidores salen del propio cubo y el DMS de cada uno del backend de DCA (solo para agrupar); las fechas salen de
//! Artus con las credenciales del `.env`. Los cubos que no traen `fec-finop` no se califican.

use std::collections::BTreeMap;

use chrono::{Datelike, Days, NaiveDate, Weekday};
use reqwest::Client;

use crate::calendario::{formato_dia, leer_fecha};
use crate::lectura;

/// Calificación de un servidor con la FechaFinOP que se espera.
pub const CALIFICACION_OK: f64 = 10.0;
/// Calificación de un servidor sin ella.
pub const CALIFICACION_MAL: f64 = 5.0;
const SIN_DMS: &str = "(sin DMS)";

pub const REGLA_TEXTO: &str = "Se usa FechaFinOP (fec-finop) del cubo. Debe estar forzosamente actualizada al día actual, sin tolerancia del día hábil anterior (el domingo no corre carga: ese día se espera la del sábado). Por servidor: 10 si tiene una FechaFinOP de esa fecha; si no, 5, y la nota dice cuál es su última FechaFinOP. Las fechas posteriores a hoy no cuentan. El DMS y el cubo promedian. Se lee desde el día 1 del mes de ayer hasta hoy; un servidor sin filas en ese periodo no se califica.";

/// Una fila de la lectura: servidor y su FechaFinOP tal como la da Artus.
#[derive(Debug, Clone)]
pub struct FilaDeFinOp {
    pub servidor: String,
    pub fecha: String,
}

/// Veredicto de un servidor.
#[derive(Debug, Clone)]
pub struct VeredictoDeServidor {
    pub servidor: String,
    /// La FechaFinOP que cuenta: la esperada si la tiene; si no, su última hasta hoy (`None` si no tiene ninguna válida).
    pub ultimo_dia: Option<NaiveDate>,
    /// `true` si tiene la FechaFinOP esperada.
    pub al_dia: bool,
    pub calificacion: f64,
    /// Filas del servidor en `ultimo_dia`.
    pub filas: i64,
    pub nota: String,
}

/// Veredicto de un DMS: promedio de sus servidores.
#[derive(Debug, Clone)]
pub struct VeredictoDeDms {
    pub dms: String,
    pub calificacion: Option<f64>,
    pub servidores: Vec<VeredictoDeServidor>,
}

/// Resultado del criterio para un cliente: el promedio de sus DMS (`None` si no hay filas que evaluar).
#[derive(Debug, Clone)]
pub struct Veredicto {
    pub calificacion: Option<f64>,
    pub dms: Vec<VeredictoDeDms>,
    pub motivo: String,
    /// La FechaFinOP que se esperaba.
    pub fecha_requerida: NaiveDate,
}

/// La FechaFinOP que se exige: la de hoy; el domingo, la del sábado (no corre carga).
pub fn fecha_requerida(hoy: NaiveDate) -> NaiveDate {
    if hoy.weekday() == Weekday::Sun { hoy - Days::new(1) } else { hoy }
}

fn promedio(valores: &[f64]) -> f64 {
    ((valores.iter().sum::<f64>() / valores.len() as f64) * 100.0).round() / 100.0
}

/// DMS de un servidor, comparando nombres sin mayúsculas, acentos ni signos: el backend y Artus no siempre los escriben igual.
fn dms_de_normalizado(dms_de: &BTreeMap<String, String>, servidor: &str) -> Option<String> {
    let buscado = crate::backend::normalizar(servidor);
    dms_de.iter().find(|(nombre, _)| crate::backend::normalizar(nombre) == buscado).map(|(_, dms)| dms.clone())
}

/// Lee de Artus el servidor y la FechaFinOP de cada fila desde el inicio del periodo hasta hoy. Devuelve también si la
/// lectura quedó completa.
#[allow(clippy::too_many_arguments)]
pub async fn leer(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    indicador: &str,
    dimension_de_servidor: &str,
    hoy: NaiveDate,
) -> Result<(Vec<FilaDeFinOp>, bool), String> {
    // Si el cubo ya se extrajo del mes a la base temporal (mismo periodo), sale de ahí sin volver a Artus.
    let lectura = lectura::leer_completa_con_indicador(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        indicador,
        &[dimension_de_servidor, crate::artus::DIMENSION_DE_FIN_DE_OP],
        crate::calendario::inicio_de_la_revision(hoy),
        hoy,
    )
    .await?;
    let filas = lectura
        .filas
        .iter()
        .filter_map(|fila| {
            Some(FilaDeFinOp { servidor: fila.valores.first()?.clone()?, fecha: fila.valores.get(1)?.clone()? })
        })
        .collect();
    Ok((filas, lectura.completa))
}

/// Califica «Información actualizada» por servidor. Un servidor con filas pero sin una fecha válida hasta hoy saca 5.
pub fn informacion_actualizada(
    filas: &[FilaDeFinOp],
    dms_de: &BTreeMap<String, String>,
    hoy: NaiveDate,
) -> Veredicto {
    let requerida = fecha_requerida(hoy);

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
        let dms = dms_de_normalizado(dms_de, &servidor).unwrap_or_else(|| SIN_DMS.to_string());
        por_dms.entry(dms).or_default().push(calificar_servidor(servidor, &fechas, requerida, hoy));
    }

    let dms: Vec<VeredictoDeDms> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let notas: Vec<f64> = servidores.iter().map(|s| s.calificacion).collect();
            VeredictoDeDms { dms: nombre, calificacion: Some(promedio(&notas)), servidores }
        })
        .collect();

    let notas_de_dms: Vec<f64> = dms.iter().filter_map(|d| d.calificacion).collect();
    if notas_de_dms.is_empty() {
        return Veredicto {
            calificacion: None,
            dms,
            motivo: "Sin servidores con filas en el mes en curso: no hay FechaFinOP que evaluar.".to_string(),
            fecha_requerida: requerida,
        };
    }
    let motivo = motivo_del_cubo(&dms, requerida, hoy);
    Veredicto { calificacion: Some(promedio(&notas_de_dms)), dms, motivo, fecha_requerida: requerida }
}

fn calificar_servidor(
    servidor: String,
    fechas: &BTreeMap<NaiveDate, i64>,
    requerida: NaiveDate,
    hoy: NaiveDate,
) -> VeredictoDeServidor {
    if let Some(filas) = fechas.get(&requerida) {
        let cual = if requerida == hoy { "la de hoy".to_string() } else { "la del sábado (hoy es domingo)".to_string() };
        return VeredictoDeServidor {
            servidor,
            ultimo_dia: Some(requerida),
            al_dia: true,
            calificacion: CALIFICACION_OK,
            filas: *filas,
            nota: format!("Su FechaFinOP es {cual} ({}): la carga está al día, así que vale 10.", formato_dia(requerida)),
        };
    }
    match fechas.iter().next_back() {
        Some((ultima, filas)) => VeredictoDeServidor {
            servidor,
            ultimo_dia: Some(*ultima),
            al_dia: false,
            calificacion: CALIFICACION_MAL,
            filas: *filas,
            nota: format!(
                "No tiene FechaFinOP del {}; su última es la del {}: debía estar actualizada al día actual, así que vale 5.",
                formato_dia(requerida),
                formato_dia(*ultima)
            ),
        },
        None => VeredictoDeServidor {
            servidor,
            ultimo_dia: None,
            al_dia: false,
            calificacion: CALIFICACION_MAL,
            filas: 0,
            nota: format!(
                "No tiene una FechaFinOP válida hasta hoy; debía tener la del {}, así que vale 5.",
                formato_dia(requerida)
            ),
        },
    }
}

fn motivo_del_cubo(dms: &[VeredictoDeDms], requerida: NaiveDate, hoy: NaiveDate) -> String {
    let servidores: Vec<&VeredictoDeServidor> = dms.iter().flat_map(|d| d.servidores.iter()).collect();
    let al_dia = servidores.iter().filter(|s| s.al_dia).count();
    let cual = if requerida == hoy { "la de hoy".to_string() } else { format!("la del {}", formato_dia(requerida)) };
    let atrasados: Vec<&str> = servidores.iter().filter(|s| !s.al_dia).map(|s| s.servidor.as_str()).collect();
    if atrasados.is_empty() {
        format!("Los {al_dia} servidores tienen FechaFinOP {cual} ({}).", formato_dia(requerida))
    } else {
        format!(
            "{al_dia} de {} servidores tienen FechaFinOP {cual} ({}). Sin ella: {}.",
            servidores.len(),
            formato_dia(requerida),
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

    fn fila(servidor: &str, fecha: &str) -> FilaDeFinOp {
        FilaDeFinOp { servidor: servidor.to_string(), fecha: fecha.to_string() }
    }

    fn dms_de() -> BTreeMap<String, String> {
        [("Norte", "SIA"), ("Sur", "SIA"), ("Centro", "QUITER")]
            .iter()
            .map(|(servidor, dms)| (servidor.to_string(), dms.to_string()))
            .collect()
    }

    #[test]
    fn con_la_fecha_de_hoy_vale_diez() {
        // Jueves 17 de diciembre de 2026.
        let hoy = dia(2026, 12, 17);
        let veredicto = informacion_actualizada(&[fila("Norte", "2026-12-17")], &dms_de(), hoy);
        assert_eq!(veredicto.calificacion, Some(10.0));
        assert!(veredicto.dms[0].servidores[0].al_dia);
    }

    #[test]
    fn el_dia_habil_anterior_ya_no_basta() {
        let hoy = dia(2026, 12, 17);
        let veredicto = informacion_actualizada(&[fila("Norte", "2026-12-16")], &dms_de(), hoy);
        assert_eq!(veredicto.calificacion, Some(5.0));
        let servidor = &veredicto.dms[0].servidores[0];
        assert!(!servidor.al_dia);
        assert_eq!(servidor.ultimo_dia, Some(dia(2026, 12, 16)));
        assert!(servidor.nota.contains("2026/12/16"));
    }

    #[test]
    fn basta_una_fecha_de_hoy_aunque_haya_otras_viejas() {
        let hoy = dia(2026, 12, 17);
        let filas = [fila("Norte", "2026-11-30"), fila("Norte", "2026-12-17")];
        assert_eq!(informacion_actualizada(&filas, &dms_de(), hoy).calificacion, Some(10.0));
    }

    #[test]
    fn las_fechas_posteriores_a_hoy_no_cuentan() {
        let hoy = dia(2026, 12, 17);
        let filas = [fila("Norte", "2026-12-31"), fila("Norte", "2026-12-15")];
        let veredicto = informacion_actualizada(&filas, &dms_de(), hoy);
        let servidor = &veredicto.dms[0].servidores[0];
        assert_eq!(servidor.calificacion, 5.0);
        assert_eq!(servidor.ultimo_dia, Some(dia(2026, 12, 15)));
    }

    #[test]
    fn el_domingo_se_espera_la_del_sabado() {
        let domingo = dia(2026, 12, 20);
        assert_eq!(fecha_requerida(domingo), dia(2026, 12, 19));
        let veredicto = informacion_actualizada(&[fila("Norte", "2026/12/19")], &dms_de(), domingo);
        assert_eq!(veredicto.calificacion, Some(10.0));
    }

    #[test]
    fn el_dms_y_el_cubo_promedian() {
        let hoy = dia(2026, 12, 17);
        let filas = [fila("Norte", "2026-12-17"), fila("Sur", "2026-12-10"), fila("Centro", "2026-12-17")];
        let veredicto = informacion_actualizada(&filas, &dms_de(), hoy);
        let sia = veredicto.dms.iter().find(|d| d.dms == "SIA").expect("SIA");
        assert_eq!(sia.calificacion, Some(7.5));
        // Promedio de los DMS: (7.5 + 10) / 2.
        assert_eq!(veredicto.calificacion, Some(8.75));
        assert!(veredicto.motivo.contains("Sur"));
    }

    #[test]
    fn sin_filas_no_hay_calificacion() {
        let veredicto = informacion_actualizada(&[], &dms_de(), dia(2026, 12, 17));
        assert_eq!(veredicto.calificacion, None);
        assert!(veredicto.dms.is_empty());
    }

    #[test]
    fn un_servidor_sin_fecha_valida_saca_cinco() {
        let hoy = dia(2026, 12, 17);
        let veredicto = informacion_actualizada(&[fila("Norte", "sin fecha")], &dms_de(), hoy);
        let servidor = &veredicto.dms[0].servidores[0];
        assert_eq!(servidor.calificacion, 5.0);
        assert_eq!(servidor.ultimo_dia, None);
    }
}
