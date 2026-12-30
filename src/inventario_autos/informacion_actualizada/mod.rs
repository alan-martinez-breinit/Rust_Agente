//! Rúbrica del cubo «Inventario Autos». Criterio: información actualizada.
//!
//! La regla se evalúa por servidor (Company), con Uds Existencia distinta de 0, y tiene dos rutas, según el DMS del servidor (SIA, QUITER e INTEGRAL van por la ruta B; los demás por la A si el cubo trae FechaFinOP, y si no por la B):
//!
//! **Ruta A: el cubo trae FechaFinOP (`fec-finop`).** No se agrupa ni se toma una fecha máxima: se mira si el servidor
//! tiene como FechaFinOP la fecha de hoy o la del día hábil anterior.
//! - Tiene la fecha de hoy: **10**.
//! - Si no, tiene la del día hábil anterior: **10** si el servidor está programado antes de medianoche y **5** si no
//!   (o si el backend no tiene dato de su programación). El dato sale de «Cargas de noche» del backend.
//! - Si no tiene ninguna de las dos (su FechaFinOP es de hace más de 1 día): **5**.
//!
//! **Ruta B: Fecha Entrada Inventario** (`fecha-entrada-inventario`), para SIA, QUITER e INTEGRAL y para los demás si el cubo no trae FechaFinOP. Se agrupa por
//! servidor con su **fecha máxima** (la última vez que entró un vehículo al inventario). Gana el primer escalón:
//! - **10**: es el día hábil anterior (o después).
//! - **9**: cae en los últimos 7 días hábiles (lunes a sábado; el domingo no cuenta y la ventana se recorre).
//! - **8**: es del mes en curso.
//! - **7**: fue el mes anterior.
//! - **5**: cualquier otra fecha.
//!
//! En las dos rutas el DMS promedia a sus servidores y el cubo promedia a sus DMS. Un servidor sin movimientos en el
//! mes en curso no se califica (no cuenta en los promedios) y su nota lo dice. La nota de cada servidor dice por qué salió
//! su calificación, y la sucursal solo sirve para esas notas: la calificación es del servidor.
//!
//! Esta parte es pura: no hace red ni lee archivos, solo califica datos ya obtenidos.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Datelike, NaiveDate};

use crate::backend::cargas_de_noche::{ProgramacionDeCarga, TramoDeCarga};
use crate::calendario::{formato_dia, leer_fecha, ultimos_dias_habiles};

/// Calificación de un servidor que cumple la regla de la ruta A y del escalón más alto de la ruta B.
pub const CALIFICACION_OK: f64 = 10.0;
/// Calificación de un servidor con su última fecha en los últimos 7 días hábiles (ruta B).
pub const CALIFICACION_ULTIMOS_DIAS_HABILES: f64 = 9.0;
/// Calificación de un servidor con su última fecha en el mes en curso (ruta B).
pub const CALIFICACION_MES_EN_CURSO: f64 = 8.0;
/// Calificación de un servidor cuya última fecha fue el mes anterior (ruta B).
pub const CALIFICACION_MES_ANTERIOR: f64 = 7.0;
/// Calificación de un servidor que no cumple la regla: la ruta A (mal) y el último escalón de la ruta B.
pub const CALIFICACION_MAL: f64 = 5.0;
/// Días hábiles de la ventana que termina en la fecha esperada (ruta B).
pub const DIAS_HABILES_DE_LA_VENTANA: usize = 7;

const SIN_SUCURSAL: &str = "(sin sucursal)";
const SIN_DMS: &str = "(sin DMS)";

/// La ruta de la regla para un servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ruta {
    /// FechaFinOP (`fec-finop`) del cubo.
    FechaFinOp,
    /// Fecha Entrada Inventario (`fecha-entrada-inventario`), con la fecha máxima por servidor.
    FechaEntradaInv,
}

impl Ruta {
    /// Cómo se llama el campo en las notas.
    pub fn campo(self) -> &'static str {
        match self {
            Ruta::FechaFinOp => "FechaFinOP",
            Ruta::FechaEntradaInv => "Fecha Entrada Inventario",
        }
    }
}

/// DMS que siempre van por Fecha Entrada Inventario, aunque el cubo traiga FechaFinOP.
pub const DMS_DE_FECHA_ENTRADA: [&str; 3] = ["SIA", "QUITER", "INTEGRAL"];

/// La ruta de un servidor según su DMS. Si el DMS está en `DMS_DE_FECHA_ENTRADA`, va por Fecha Entrada Inventario.
/// Si no, va por FechaFinOP cuando el cubo la trae, y por Fecha Entrada Inventario cuando no. `forzada` (de
/// `RUTA_INVENTARIO`) manda sobre todo lo demás.
pub fn ruta_del_servidor(dms: &str, tiene_fin_op: bool, forzada: Option<Ruta>) -> Ruta {
    if let Some(ruta) = forzada {
        return ruta;
    }
    let dms = crate::backend::normalizar(dms);
    if DMS_DE_FECHA_ENTRADA.iter().any(|nombre| crate::backend::normalizar(nombre) == dms) {
        return Ruta::FechaEntradaInv;
    }
    if tiene_fin_op { Ruta::FechaFinOp } else { Ruta::FechaEntradaInv }
}

/// Lee `RUTA_INVENTARIO` (`fin-op` o `entrada`) y comprueba que el cubo traiga ese campo. Sin variable, `Ok(None)`.
/// Falla si el cubo no trae ninguno de los dos campos.
pub fn forzada_desde_env(texto: Option<&str>, tiene_fin_op: bool, tiene_entrada: bool) -> Result<Option<Ruta>, String> {
    if !tiene_fin_op && !tiene_entrada {
        return Err("al cubo de inventario le faltan fec-finop y fecha-entrada-inventario".to_string());
    }
    let texto = texto.map(|valor| valor.trim().to_lowercase()).filter(|valor| !valor.is_empty());
    match texto.as_deref() {
        None => Ok(None),
        Some("fin-op") | Some("finop") if tiene_fin_op => Ok(Some(Ruta::FechaFinOp)),
        Some("fin-op") | Some("finop") => Err("RUTA_INVENTARIO=fin-op, pero el cubo no trae fec-finop".to_string()),
        Some("entrada") | Some("entrada-inv") if tiene_entrada => Ok(Some(Ruta::FechaEntradaInv)),
        Some("entrada") | Some("entrada-inv") => {
            Err("RUTA_INVENTARIO=entrada, pero el cubo no trae fecha-entrada-inventario".to_string())
        }
        Some(otra) => Err(format!("RUTA_INVENTARIO=«{otra}» no se conoce; usa «fin-op» o «entrada»")),
    }
}

/// Una fila de la lectura: servidor, sucursal (si el cubo la trae), la fecha de la ruta tal como la da Artus y existencia.
#[derive(Debug, Clone)]
pub struct FilaDeInventario {
    pub servidor: String,
    pub sucursal: Option<String>,
    pub fecha: String,
    pub unidades: f64,
}

/// Un movimiento: una fecha con su existencia.
#[derive(Debug, Clone, Copy)]
pub struct Movimiento {
    pub fecha: NaiveDate,
    pub unidades: f64,
}

/// Los movimientos de una sucursal.
#[derive(Debug, Clone)]
pub struct SucursalObservada {
    pub sucursal: String,
    pub movimientos: Vec<Movimiento>,
}

/// Un servidor con sus sucursales y el DMS al que pertenece.
#[derive(Debug, Clone)]
pub struct ServidorObservado {
    pub servidor: String,
    pub dms: String,
    pub sucursales: Vec<SucursalObservada>,
}

/// Un servidor del DMS sin movimientos en el mes en curso: no se califica.
#[derive(Debug, Clone)]
pub struct SinInformacion {
    pub servidor: String,
    pub dms: String,
}

/// Por qué un servidor sacó su calificación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Escalon {
    // Ruta A (FechaFinOP).
    /// Su FechaFinOP es la de hoy.
    FinOpHoy,
    /// Su FechaFinOP es la del día hábil anterior y está programado antes de medianoche.
    FinOpAnteriorAntesDeMedianoche,
    /// Su FechaFinOP es la del día hábil anterior pero no está programado antes de medianoche.
    FinOpAnteriorDespuesDeMedianoche,
    /// Su FechaFinOP es la del día hábil anterior y el backend no tiene dato de su programación.
    FinOpAnteriorSinProgramacion,
    /// No tiene FechaFinOP de hoy ni del día hábil anterior.
    FinOpAtrasada,
    // Ruta B (Fecha Entrada Inventario).
    DiaHabilAnterior,
    UltimosDiasHabiles,
    MesEnCurso,
    MesAnterior,
    DosMesesOMas,
}

impl Escalon {
    pub fn calificacion(self) -> f64 {
        match self {
            Escalon::FinOpHoy | Escalon::FinOpAnteriorAntesDeMedianoche | Escalon::DiaHabilAnterior => CALIFICACION_OK,
            Escalon::UltimosDiasHabiles => CALIFICACION_ULTIMOS_DIAS_HABILES,
            Escalon::MesEnCurso => CALIFICACION_MES_EN_CURSO,
            Escalon::MesAnterior => CALIFICACION_MES_ANTERIOR,
            Escalon::FinOpAnteriorDespuesDeMedianoche
            | Escalon::FinOpAnteriorSinProgramacion
            | Escalon::FinOpAtrasada
            | Escalon::DosMesesOMas => CALIFICACION_MAL,
        }
    }

    /// Todos los escalones, de mejor a peor (para contarlos en el motivo).
    const TODOS: [Escalon; 10] = [
        Escalon::FinOpHoy,
        Escalon::FinOpAnteriorAntesDeMedianoche,
        Escalon::FinOpAnteriorDespuesDeMedianoche,
        Escalon::FinOpAnteriorSinProgramacion,
        Escalon::FinOpAtrasada,
        Escalon::DiaHabilAnterior,
        Escalon::UltimosDiasHabiles,
        Escalon::MesEnCurso,
        Escalon::MesAnterior,
        Escalon::DosMesesOMas,
    ];

    pub fn descripcion_corta(self) -> &'static str {
        match self {
            Escalon::FinOpHoy => "con FechaFinOP de hoy",
            Escalon::FinOpAnteriorAntesDeMedianoche => {
                "con FechaFinOP del día hábil anterior y programados antes de medianoche"
            }
            Escalon::FinOpAnteriorDespuesDeMedianoche => {
                "con FechaFinOP del día hábil anterior pero programados después de medianoche"
            }
            Escalon::FinOpAnteriorSinProgramacion => {
                "con FechaFinOP del día hábil anterior y sin dato de su programación"
            }
            Escalon::FinOpAtrasada => "sin FechaFinOP de hoy ni del día hábil anterior",
            Escalon::DiaHabilAnterior => "con su última Fecha Entrada Inventario en el día hábil anterior",
            Escalon::UltimosDiasHabiles => "con su última fecha dentro de los últimos 7 días hábiles",
            Escalon::MesEnCurso => "con su última fecha en el mes en curso",
            Escalon::MesAnterior => "con su última fecha el mes anterior",
            Escalon::DosMesesOMas => "con su última fecha hace 2 meses o más",
        }
    }
}

/// Una sucursal en el veredicto: la fecha que cuenta y si llega al día.
#[derive(Debug, Clone)]
pub struct VeredictoDeSucursal {
    pub sucursal: String,
    /// Ruta A: su FechaFinOP de hoy o del día hábil anterior (`None` si no tiene ninguna). Ruta B: su última fecha.
    pub ultimo_movimiento: Option<NaiveDate>,
    /// `true` si llega al día hábil anterior (o después).
    pub al_dia: bool,
}

/// Veredicto de un servidor.
#[derive(Debug, Clone)]
pub struct VeredictoDeServidor {
    pub servidor: String,
    /// La ruta que usó este servidor, según su DMS.
    pub ruta: Ruta,
    /// Ruta A: la FechaFinOP que cuenta (hoy o el día hábil anterior; `None` si no tiene ninguna). Ruta B: su fecha máxima.
    pub ultimo_dia: Option<NaiveDate>,
    /// `true` si llega al día hábil anterior (o después).
    pub al_dia: bool,
    /// `None` si no tuvo movimientos en el mes en curso (no se califica).
    pub calificacion: Option<f64>,
    pub escalon: Option<Escalon>,
    /// Existencia del servidor en la fecha que cuenta.
    pub unidades: i64,
    pub sucursales: Vec<VeredictoDeSucursal>,
    /// Por qué salió esa calificación.
    pub nota: Option<String>,
}

/// Veredicto de un DMS: promedio de sus servidores con nota. `None` si ninguno tiene nota.
#[derive(Debug, Clone)]
pub struct VeredictoDeDms {
    pub dms: String,
    pub calificacion: Option<f64>,
    pub servidores: Vec<VeredictoDeServidor>,
}

/// Resultado del criterio para un cliente: el promedio de sus DMS.
#[derive(Debug, Clone)]
pub struct Veredicto {
    pub calificacion: f64,
    pub dms: Vec<VeredictoDeDms>,
    pub motivo: String,
}

/// Agrupa las filas en servidores con sus sucursales. Solo cuentan las filas con existencia distinta de 0 y con una
/// fecha válida. Un servidor sin DMS en el backend queda en «(sin DMS)».
pub fn observar(filas: &[FilaDeInventario], dms_de: &BTreeMap<String, String>) -> Vec<ServidorObservado> {
    // servidor -> sucursal -> fecha -> existencia
    let mut mapa: BTreeMap<String, BTreeMap<String, BTreeMap<NaiveDate, f64>>> = BTreeMap::new();
    for fila in filas {
        if fila.unidades.abs() < 1e-9 {
            continue;
        }
        let Some(fecha) = leer_fecha(&fila.fecha) else {
            continue;
        };
        let sucursal = fila
            .sucursal
            .clone()
            .filter(|nombre| !nombre.trim().is_empty())
            .unwrap_or_else(|| SIN_SUCURSAL.to_string());
        *mapa
            .entry(fila.servidor.clone())
            .or_default()
            .entry(sucursal)
            .or_default()
            .entry(fecha)
            .or_insert(0.0) += fila.unidades;
    }
    mapa.into_iter()
        .map(|(servidor, sucursales)| ServidorObservado {
            dms: dms_de_normalizado(dms_de, &servidor).unwrap_or_else(|| SIN_DMS.to_string()),
            servidor,
            sucursales: sucursales
                .into_iter()
                .map(|(sucursal, fechas)| SucursalObservada {
                    sucursal,
                    movimientos: fechas.into_iter().map(|(fecha, unidades)| Movimiento { fecha, unidades }).collect(),
                })
                .collect(),
        })
        .collect()
}

/// DMS de un servidor, comparando nombres sin mayúsculas, acentos ni signos: el backend y Artus no siempre los escriben igual.
fn dms_de_normalizado(dms_de: &BTreeMap<String, String>, servidor: &str) -> Option<String> {
    let buscado = crate::backend::normalizar(servidor);
    dms_de.iter().find(|(nombre, _)| crate::backend::normalizar(nombre) == buscado).map(|(_, dms)| dms.clone())
}

/// Los servidores del DMS que no aparecen en lo observado: no tuvieron movimientos en el mes en curso.
pub fn servidores_sin_informacion(
    observados: &[ServidorObservado],
    dms_de: &BTreeMap<String, String>,
) -> Vec<SinInformacion> {
    let vistos: BTreeSet<String> = observados.iter().map(|o| crate::backend::normalizar(&o.servidor)).collect();
    dms_de
        .iter()
        .filter(|(servidor, _)| !vistos.contains(&crate::backend::normalizar(servidor)))
        .map(|(servidor, dms)| SinInformacion { servidor: servidor.clone(), dms: dms.clone() })
        .collect()
}

/// Califica «información actualizada» por servidor. Cada servidor usa la ruta que le dé `ruta_de(servidor, dms)`.
/// `programacion` dice, por servidor, si corre antes de medianoche; solo la ruta A la usa.
pub fn informacion_actualizada(
    observados: &[ServidorObservado],
    sin_informacion: &[SinInformacion],
    fecha_esperada: NaiveDate,
    hoy: NaiveDate,
    programacion: &BTreeMap<String, ProgramacionDeCarga>,
    ruta_de: impl Fn(&str, &str) -> Ruta,
) -> Veredicto {
    let ventana = ultimos_dias_habiles(fecha_esperada, DIAS_HABILES_DE_LA_VENTANA);
    armar_veredicto(observados, sin_informacion, &ruta_de, |observado, ruta| match ruta {
        Ruta::FechaFinOp => {
            calificar_servidor_fin_op(observado, fecha_esperada, hoy, programacion.get(&observado.servidor))
        }
        Ruta::FechaEntradaInv => calificar_servidor_entrada_inv(observado, &ventana, fecha_esperada, hoy),
    })
}

/// Todos los servidores por la ruta A (pruebas).
#[cfg(test)]
pub fn informacion_actualizada_fin_op(
    observados: &[ServidorObservado],
    sin_informacion: &[SinInformacion],
    fecha_esperada: NaiveDate,
    hoy: NaiveDate,
    programacion: &BTreeMap<String, ProgramacionDeCarga>,
) -> Veredicto {
    informacion_actualizada(observados, sin_informacion, fecha_esperada, hoy, programacion, |_, _| Ruta::FechaFinOp)
}

/// Todos los servidores por la ruta B (pruebas).
#[cfg(test)]
pub fn informacion_actualizada_entrada_inv(
    observados: &[ServidorObservado],
    sin_informacion: &[SinInformacion],
    fecha_esperada: NaiveDate,
    hoy: NaiveDate,
) -> Veredicto {
    informacion_actualizada(observados, sin_informacion, fecha_esperada, hoy, &BTreeMap::new(), |_, _| {
        Ruta::FechaEntradaInv
    })
}

/// Reúne los veredictos de los servidores por DMS y calcula los promedios del DMS y del cubo.
fn armar_veredicto(
    observados: &[ServidorObservado],
    sin_informacion: &[SinInformacion],
    ruta_de: &dyn Fn(&str, &str) -> Ruta,
    calificar: impl Fn(&ServidorObservado, Ruta) -> VeredictoDeServidor,
) -> Veredicto {
    let mut por_dms: BTreeMap<String, Vec<VeredictoDeServidor>> = BTreeMap::new();
    for observado in observados {
        let ruta = ruta_de(observado.servidor.as_str(), observado.dms.as_str());
        por_dms.entry(observado.dms.clone()).or_default().push(calificar(observado, ruta));
    }
    for faltante in sin_informacion {
        let ruta = ruta_de(faltante.servidor.as_str(), faltante.dms.as_str());
        por_dms.entry(faltante.dms.clone()).or_default().push(VeredictoDeServidor {
            servidor: faltante.servidor.clone(),
            ruta,
            ultimo_dia: None,
            al_dia: false,
            calificacion: None,
            escalon: None,
            unidades: 0,
            sucursales: Vec::new(),
            nota: Some(nota_sin_movimientos(ruta)),
        });
    }

    let dms: Vec<VeredictoDeDms> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let calificaciones: Vec<f64> = servidores.iter().filter_map(|s| s.calificacion).collect();
            VeredictoDeDms { dms: nombre, calificacion: promedio_opcional(&calificaciones), servidores }
        })
        .collect();

    let calificaciones_de_dms: Vec<f64> = dms.iter().filter_map(|d| d.calificacion).collect();
    if calificaciones_de_dms.is_empty() {
        return Veredicto {
            calificacion: 0.0,
            dms,
            motivo: "Sin servidores con movimientos de FechaFinOP ni de Fecha Entrada Inventario en el mes en curso."
                .to_string(),
        };
    }
    let calificacion = promedio(&calificaciones_de_dms);
    let motivo = motivo_del_cubo(&dms);
    Veredicto { calificacion, dms, motivo }
}

fn nota_sin_movimientos(ruta: Ruta) -> String {
    format!("Sin movimientos de {} con existencia en el mes en curso: no se califica.", ruta.campo())
}

/// Las sucursales de un servidor para el veredicto, sin la sucursal de relleno cuando el cubo no trae la dimensión.
fn solo_sucursales_reales(sucursales: Vec<VeredictoDeSucursal>) -> Vec<VeredictoDeSucursal> {
    if sucursales.iter().all(|s| s.sucursal == SIN_SUCURSAL) { Vec::new() } else { sucursales }
}

// ───────────────────────────── Ruta A: FechaFinOP ─────────────────────────────

fn calificar_servidor_fin_op(
    observado: &ServidorObservado,
    fecha_esperada: NaiveDate,
    hoy: NaiveDate,
    programacion: Option<&ProgramacionDeCarga>,
) -> VeredictoDeServidor {
    // Una FechaFinOP posterior a hoy (p. ej. un cierre de mes) no es la fecha de hoy ni la del día hábil anterior.
    let fechas: BTreeSet<NaiveDate> = observado
        .sucursales
        .iter()
        .flat_map(|s| s.movimientos.iter().map(|m| m.fecha))
        .filter(|fecha| *fecha <= hoy)
        .collect();
    let ultimo_pasado = fechas.iter().next_back().copied();
    // El día hábil anterior (o una fecha entre él y hoy, p. ej. el domingo de un lunes).
    let del_dia_anterior =
        if fecha_esperada < hoy { fechas.range(fecha_esperada..hoy).next_back().copied() } else { None };

    let (escalon, fecha) = if fechas.contains(&hoy) {
        (Escalon::FinOpHoy, Some(hoy))
    } else if let Some(anterior) = del_dia_anterior {
        let escalon = match programacion.map(|p| p.tramo) {
            Some(TramoDeCarga::AntesDeMedianoche) => Escalon::FinOpAnteriorAntesDeMedianoche,
            Some(TramoDeCarga::DespuesDeMedianoche) => Escalon::FinOpAnteriorDespuesDeMedianoche,
            None => Escalon::FinOpAnteriorSinProgramacion,
        };
        (escalon, Some(anterior))
    } else {
        (Escalon::FinOpAtrasada, None)
    };

    // Por sucursal solo se dice si tiene la FechaFinOP de hoy o del día hábil anterior.
    let sucursales = solo_sucursales_reales(
        observado
            .sucursales
            .iter()
            .map(|sucursal| {
                let fechas_de_la_sucursal: BTreeSet<NaiveDate> =
                    sucursal.movimientos.iter().map(|m| m.fecha).filter(|f| *f <= hoy).collect();
                let la_que_cuenta = if fechas_de_la_sucursal.contains(&hoy) {
                    Some(hoy)
                } else if fecha_esperada < hoy {
                    fechas_de_la_sucursal.range(fecha_esperada..hoy).next_back().copied()
                } else {
                    None
                };
                VeredictoDeSucursal {
                    sucursal: sucursal.sucursal.clone(),
                    ultimo_movimiento: la_que_cuenta,
                    al_dia: la_que_cuenta.is_some(),
                }
            })
            .collect(),
    );

    let unidades: f64 = match fecha {
        Some(fecha) => observado
            .sucursales
            .iter()
            .flat_map(|s| s.movimientos.iter())
            .filter(|m| m.fecha == fecha)
            .map(|m| m.unidades)
            .sum(),
        None => 0.0,
    };
    let nota = nota_fin_op(&observado.servidor, escalon, fecha.or(ultimo_pasado), programacion, fecha_esperada, hoy, &sucursales);

    VeredictoDeServidor {
        servidor: observado.servidor.clone(),
        ruta: Ruta::FechaFinOp,
        ultimo_dia: fecha.or(ultimo_pasado),
        al_dia: fecha.is_some(),
        calificacion: Some(escalon.calificacion()),
        escalon: Some(escalon),
        unidades: unidades.round() as i64,
        sucursales,
        nota: Some(nota),
    }
}

fn nota_fin_op(
    _servidor: &str,
    escalon: Escalon,
    ultimo: Option<NaiveDate>,
    programacion: Option<&ProgramacionDeCarga>,
    fecha_esperada: NaiveDate,
    hoy: NaiveDate,
    sucursales: &[VeredictoDeSucursal],
) -> String {
    let horario = programacion
        .map(|p| format!("{} ejecuciones antes y {} después", p.ejecuciones_antes, p.ejecuciones_despues))
        .unwrap_or_default();
    let dia_anterior = formato_dia(fecha_esperada);
    let razon = match escalon {
        Escalon::FinOpHoy => format!("Usa FechaFinOP. Su fecha es hoy ({}), así que vale 10.", formato_dia(hoy)),
        Escalon::FinOpAnteriorAntesDeMedianoche => format!(
            "Usa FechaFinOP. Su fecha es el día hábil anterior ({dia_anterior}) y corre antes de medianoche ({horario}), así que vale 10."
        ),
        Escalon::FinOpAnteriorDespuesDeMedianoche => format!(
            "Usa FechaFinOP. Su fecha es el día hábil anterior ({dia_anterior}), pero corre después de medianoche ({horario}), así que vale 5."
        ),
        Escalon::FinOpAnteriorSinProgramacion => format!(
            "Usa FechaFinOP. Su fecha es el día hábil anterior ({dia_anterior}), pero no hay dato de su horario de ejecución en Cargas de noche, así que vale 5."
        ),
        Escalon::FinOpAtrasada => match ultimo {
            Some(fecha) => format!(
                "Usa FechaFinOP. Su última fecha es {}, y no es de hoy ({}) ni del día hábil anterior ({dia_anterior}), así que vale 5.",
                formato_dia(fecha),
                formato_dia(hoy)
            ),
            None => "Usa FechaFinOP. No tiene ninguna fecha hasta hoy, así que vale 5.".to_string(),
        },
        _ => String::new(),
    };
    format!("{razon}{}", texto_de_sucursales_fin_op(sucursales))
}

/// Qué sucursales tienen la fecha que cuenta y cuáles no.
fn texto_de_sucursales_fin_op(sucursales: &[VeredictoDeSucursal]) -> String {
    if sucursales.is_empty() {
        return String::new();
    }
    let al_dia: Vec<&str> = sucursales.iter().filter(|s| s.al_dia).map(|s| s.sucursal.as_str()).collect();
    let atrasadas: Vec<&str> = sucursales.iter().filter(|s| !s.al_dia).map(|s| s.sucursal.as_str()).collect();
    let mut texto = String::new();
    if !al_dia.is_empty() {
        texto.push_str(&format!(" Sucursales al día: {}.", al_dia.join(", ")));
    }
    if !atrasadas.is_empty() {
        texto.push_str(&format!(" Sucursales atrasadas: {}.", atrasadas.join(", ")));
    }
    texto
}

// ───────────────────── Ruta B: Fecha Entrada Inventario ─────────────────────

fn calificar_servidor_entrada_inv(
    observado: &ServidorObservado,
    ventana: &[NaiveDate],
    fecha_esperada: NaiveDate,
    hoy: NaiveDate,
) -> VeredictoDeServidor {
    let sucursales = solo_sucursales_reales(
        observado
            .sucursales
            .iter()
            .map(|s| {
                let ultimo = s.movimientos.iter().map(|m| m.fecha).max();
                VeredictoDeSucursal {
                    sucursal: s.sucursal.clone(),
                    ultimo_movimiento: ultimo,
                    al_dia: ultimo.is_some_and(|fecha| fecha >= fecha_esperada),
                }
            })
            .collect(),
    );

    // La fecha máxima del servidor, agrupando todas sus sucursales.
    let Some(ultimo) = observado.sucursales.iter().flat_map(|s| s.movimientos.iter().map(|m| m.fecha)).max() else {
        return VeredictoDeServidor {
            servidor: observado.servidor.clone(),
            ruta: Ruta::FechaEntradaInv,
            ultimo_dia: None,
            al_dia: false,
            calificacion: None,
            escalon: None,
            unidades: 0,
            sucursales,
            nota: Some(nota_sin_movimientos(Ruta::FechaEntradaInv)),
        };
    };

    let meses = meses_atras(hoy, ultimo);
    let escalon = escalon_de_ultima_fecha(ultimo, fecha_esperada, hoy, ventana);

    let unidades: f64 = observado
        .sucursales
        .iter()
        .flat_map(|s| s.movimientos.iter())
        .filter(|m| m.fecha == ultimo)
        .map(|m| m.unidades)
        .sum();
    let nota = nota_entrada_inv(&observado.servidor, escalon, ultimo, ventana, meses, fecha_esperada, &sucursales);

    VeredictoDeServidor {
        servidor: observado.servidor.clone(),
        ruta: Ruta::FechaEntradaInv,
        ultimo_dia: Some(ultimo),
        al_dia: escalon == Escalon::DiaHabilAnterior,
        calificacion: Some(escalon.calificacion()),
        escalon: Some(escalon),
        unidades: unidades.round() as i64,
        sucursales,
        nota: Some(nota),
    }
}

/// Escalón de una última fecha (ruta B), compartido con Inventario Refacciones: 10 si llega al día hábil anterior (o
/// después); 9 si cae en la ventana de los últimos días hábiles; 8 si es del mes en curso; 7 si es del mes anterior;
/// 5 en cualquier otro caso.
pub fn escalon_de_ultima_fecha(
    ultimo: NaiveDate,
    fecha_esperada: NaiveDate,
    hoy: NaiveDate,
    ventana: &[NaiveDate],
) -> Escalon {
    let meses = meses_atras(hoy, ultimo);
    if ultimo >= fecha_esperada {
        Escalon::DiaHabilAnterior
    } else if ventana.contains(&ultimo) {
        Escalon::UltimosDiasHabiles
    } else if meses <= 0 {
        Escalon::MesEnCurso
    } else if meses == 1 {
        Escalon::MesAnterior
    } else {
        Escalon::DosMesesOMas
    }
}

/// Meses de calendario entre la fecha y el periodo que se evalúa (0 = el mes del periodo, 1 = el anterior…). El periodo es
/// el del día de ayer: el día 1 de cada mes, «el mes del periodo» es el que acaba de terminar.
fn meses_atras(hoy: NaiveDate, fecha: NaiveDate) -> i32 {
    let fin = crate::calendario::fin_del_periodo(hoy);
    (fin.year() * 12 + fin.month() as i32) - (fecha.year() * 12 + fecha.month() as i32)
}

fn nota_entrada_inv(
    _servidor: &str,
    escalon: Escalon,
    ultimo: NaiveDate,
    ventana: &[NaiveDate],
    meses: i32,
    fecha_esperada: NaiveDate,
    sucursales: &[VeredictoDeSucursal],
) -> String {
    let esperada = formato_dia(fecha_esperada);
    let fecha = formato_dia(ultimo);
    let razon = match escalon {
        Escalon::DiaHabilAnterior => {
            format!("Su última Fecha Entrada Inventario es {fecha}, el día hábil anterior ({esperada}) o después.")
        }
        Escalon::UltimosDiasHabiles => {
            let desde = ventana.iter().min().copied().unwrap_or(fecha_esperada);
            format!(
                "Su última Fecha Entrada Inventario es {fecha}. No llega al día hábil anterior ({esperada}), pero está dentro de los últimos {DIAS_HABILES_DE_LA_VENTANA} días hábiles ({} a {esperada}).",
                formato_dia(desde)
            )
        }
        Escalon::MesEnCurso => format!(
            "Su última Fecha Entrada Inventario es {fecha}. Está fuera de los últimos {DIAS_HABILES_DE_LA_VENTANA} días hábiles, pero es del mes en curso."
        ),
        Escalon::MesAnterior => format!("Su última Fecha Entrada Inventario es {fecha}, del mes anterior."),
        Escalon::DosMesesOMas => format!("Su última Fecha Entrada Inventario es {fecha}, hace {meses} meses."),
        _ => String::new(),
    };
    format!("{razon} Vale {:.0}.{}", escalon.calificacion(), texto_de_sucursales(sucursales))
}

/// Qué sucursales llegan al día hábil anterior y cuáles no (con su última fecha).
fn texto_de_sucursales(sucursales: &[VeredictoDeSucursal]) -> String {
    if sucursales.is_empty() {
        return String::new();
    }
    let al_dia: Vec<&str> = sucursales.iter().filter(|s| s.al_dia).map(|s| s.sucursal.as_str()).collect();
    let atrasadas: Vec<String> = sucursales
        .iter()
        .filter(|s| !s.al_dia)
        .map(|s| match s.ultimo_movimiento {
            Some(fecha) => format!("{} (última fecha {})", s.sucursal, formato_dia(fecha)),
            None => format!("{} (sin fecha)", s.sucursal),
        })
        .collect();
    let mut texto = String::new();
    if !al_dia.is_empty() {
        texto.push_str(&format!(" Sucursales al día: {}.", al_dia.join(", ")));
    }
    if !atrasadas.is_empty() {
        texto.push_str(&format!(" Sucursales atrasadas: {}.", atrasadas.join("; ")));
    }
    texto
}

// ───────────────────────────────── Promedios ─────────────────────────────────

/// Cuántos servidores sacaron cada calificación, en palabras, y cuántos no se califican.
fn motivo_del_cubo(dms: &[VeredictoDeDms]) -> String {
    let todos: Vec<&VeredictoDeServidor> = dms.iter().flat_map(|d| d.servidores.iter()).collect();
    let con_nota = todos.iter().filter(|s| s.calificacion.is_some()).count();
    let sin_nota = todos.len() - con_nota;
    let partes: Vec<String> = Escalon::TODOS
        .iter()
        .filter_map(|escalon| {
            let n = todos.iter().filter(|s| s.escalon == Some(*escalon)).count();
            (n > 0).then(|| format!("{n} {} ({:.0})", escalon.descripcion_corta(), escalon.calificacion()))
        })
        .collect();
    let mut motivo = format!("De {con_nota} servidores calificados: {}. El DMS y el cubo promedian.", partes.join("; "));
    if sin_nota > 0 {
        motivo.push_str(&format!(" {sin_nota} servidor(es) sin movimientos en el mes en curso no se califican."));
    }
    motivo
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

    /// Hoy es martes 15 de diciembre de 2026; el día hábil anterior es el lunes 14.
    fn hoy() -> NaiveDate {
        dia(2026, 12, 15)
    }

    fn esperada() -> NaiveDate {
        dia(2026, 12, 14)
    }

    fn fila(servidor: &str, sucursal: &str, fecha: &str, unidades: f64) -> FilaDeInventario {
        FilaDeInventario {
            servidor: servidor.to_string(),
            sucursal: Some(sucursal.to_string()),
            fecha: fecha.to_string(),
            unidades,
        }
    }

    fn servidor_con(fechas: &[&str]) -> Vec<ServidorObservado> {
        let filas: Vec<FilaDeInventario> = fechas.iter().map(|f| fila("A", "Suc 1", f, 10.0)).collect();
        observar(&filas, &BTreeMap::from([("A".to_string(), "X".to_string())]))
    }

    fn programado(tramo: TramoDeCarga) -> BTreeMap<String, ProgramacionDeCarga> {
        let (antes, despues) = if tramo == TramoDeCarga::AntesDeMedianoche { (30, 2) } else { (2, 30) };
        BTreeMap::from([(
            "A".to_string(),
            ProgramacionDeCarga { tramo, ejecuciones_antes: antes, ejecuciones_despues: despues },
        )])
    }

    // ── Ruta A ──

    fn fin_op(fechas: &[&str], programacion: &BTreeMap<String, ProgramacionDeCarga>) -> VeredictoDeServidor {
        let veredicto = informacion_actualizada_fin_op(&servidor_con(fechas), &[], esperada(), hoy(), programacion);
        assert_eq!(veredicto.dms[0].servidores[0].ruta, Ruta::FechaFinOp);
        veredicto.dms[0].servidores[0].clone()
    }

    #[test]
    fn fin_op_de_hoy_vale_diez_sin_preguntar_por_la_medianoche() {
        let servidor = fin_op(&["2026-12-15"], &BTreeMap::new());
        assert_eq!(servidor.calificacion, Some(10.0));
        assert_eq!(servidor.escalon, Some(Escalon::FinOpHoy));
        assert_eq!(servidor.ultimo_dia, Some(hoy()));
        assert!(servidor.al_dia);
        assert!(servidor.nota.as_deref().expect("nota").contains("Su fecha es hoy (2026/12/15)"));
    }

    #[test]
    fn fin_op_del_dia_habil_anterior_depende_de_la_medianoche() {
        let antes = fin_op(&["2026-12-14"], &programado(TramoDeCarga::AntesDeMedianoche));
        assert_eq!(antes.calificacion, Some(10.0));
        assert_eq!(antes.escalon, Some(Escalon::FinOpAnteriorAntesDeMedianoche));
        assert!(antes.nota.as_deref().expect("nota").contains("30 ejecuciones antes y 2 después"));

        let despues = fin_op(&["2026-12-14"], &programado(TramoDeCarga::DespuesDeMedianoche));
        assert_eq!(despues.calificacion, Some(5.0));
        assert_eq!(despues.escalon, Some(Escalon::FinOpAnteriorDespuesDeMedianoche));
        assert!(despues.nota.as_deref().expect("nota").contains("corre después de medianoche"));
        // Aun con 5, su FechaFinOP sí es la del día hábil anterior.
        assert!(despues.al_dia);
    }

    #[test]
    fn fin_op_del_dia_habil_anterior_sin_dato_de_programacion_vale_cinco_y_lo_dice() {
        let servidor = fin_op(&["2026-12-14"], &BTreeMap::new());
        assert_eq!(servidor.calificacion, Some(5.0));
        assert_eq!(servidor.escalon, Some(Escalon::FinOpAnteriorSinProgramacion));
        assert!(servidor.nota.as_deref().expect("nota").contains("no hay dato de su horario de ejecución"));
    }

    #[test]
    fn fin_op_de_hace_mas_de_un_dia_vale_cinco_aunque_corra_antes_de_medianoche() {
        let servidor = fin_op(&["2026-12-12"], &programado(TramoDeCarga::AntesDeMedianoche));
        assert_eq!(servidor.calificacion, Some(5.0));
        assert_eq!(servidor.escalon, Some(Escalon::FinOpAtrasada));
        assert_eq!(servidor.ultimo_dia, Some(dia(2026, 12, 12)), "la última fecha de la ruta A");
        assert!(!servidor.al_dia);
        assert_eq!(servidor.unidades, 0);
        let nota = servidor.nota.expect("nota");
        assert!(nota.contains("Su última fecha es 2026/12/12, y no es de hoy (2026/12/15) ni del día hábil anterior (2026/12/14)"), "{nota}");
    }

    #[test]
    fn fin_op_no_toma_el_maximo_una_fecha_futura_no_cuenta() {
        // El cierre de mes futuro (con existencia) no es hoy ni el día hábil anterior.
        assert_eq!(fin_op(&["2026-12-31"], &BTreeMap::new()).escalon, Some(Escalon::FinOpAtrasada));
        // Y no tapa la fecha de hoy.
        assert_eq!(fin_op(&["2026-12-31", "2026-12-15"], &BTreeMap::new()).escalon, Some(Escalon::FinOpHoy));
        // Tampoco las fechas viejas del año tapan la de hoy ni cuentan por sí solas.
        assert_eq!(fin_op(&["2026-10-31", "2026-12-15"], &BTreeMap::new()).escalon, Some(Escalon::FinOpHoy));
        assert_eq!(fin_op(&["2026-10-31", "2026-11-30"], &BTreeMap::new()).escalon, Some(Escalon::FinOpAtrasada));
    }

    #[test]
    fn fin_op_hoy_gana_aunque_tambien_tenga_el_dia_anterior() {
        let servidor = fin_op(&["2026-12-14", "2026-12-15"], &programado(TramoDeCarga::DespuesDeMedianoche));
        assert_eq!(servidor.escalon, Some(Escalon::FinOpHoy));
    }

    #[test]
    fn fin_op_en_lunes_el_domingo_o_el_sabado_son_el_dia_anterior() {
        // Hoy lunes 14: el día hábil anterior (ya ajustado por movimiento) es el sábado 12; el domingo 13 está entre él y hoy.
        let hoy = dia(2026, 12, 14);
        let esperada = dia(2026, 12, 12);
        let programacion = programado(TramoDeCarga::AntesDeMedianoche);
        for fecha in ["2026-12-12", "2026-12-13"] {
            let veredicto = informacion_actualizada_fin_op(&servidor_con(&[fecha]), &[], esperada, hoy, &programacion);
            assert_eq!(
                veredicto.dms[0].servidores[0].escalon,
                Some(Escalon::FinOpAnteriorAntesDeMedianoche),
                "{fecha}"
            );
        }
        let viernes = informacion_actualizada_fin_op(&servidor_con(&["2026-12-11"]), &[], esperada, hoy, &programacion);
        assert_eq!(viernes.dms[0].servidores[0].escalon, Some(Escalon::FinOpAtrasada));
    }

    #[test]
    fn fin_op_la_existencia_en_cero_no_cuenta() {
        let filas = vec![fila("A", "S", "2026-12-15", 0.0), fila("A", "S", "2026-12-14", 3.0)];
        let observados = observar(&filas, &BTreeMap::new());
        let veredicto =
            informacion_actualizada_fin_op(&observados, &[], esperada(), hoy(), &programado(TramoDeCarga::AntesDeMedianoche));
        assert_eq!(veredicto.dms[0].servidores[0].escalon, Some(Escalon::FinOpAnteriorAntesDeMedianoche));
        assert_eq!(veredicto.dms[0].servidores[0].unidades, 3);
    }

    #[test]
    fn fin_op_las_sucursales_dicen_cuales_tienen_la_fecha_de_hoy_o_del_dia_anterior() {
        let filas = vec![
            fila("A", "Cupra", "2026-12-15", 3.0),
            fila("A", "Seat", "2026-12-14", 4.0),
            fila("A", "VW Comerciales", "2026-11-30", 5.0),
        ];
        let observados = observar(&filas, &BTreeMap::from([("A".to_string(), "GDS".to_string())]));
        let veredicto = informacion_actualizada_fin_op(&observados, &[], esperada(), hoy(), &BTreeMap::new());
        let a = &veredicto.dms[0].servidores[0];
        assert_eq!(a.escalon, Some(Escalon::FinOpHoy));
        // La existencia es la de la fecha de hoy: solo Cupra.
        assert_eq!(a.unidades, 3);
        let nota = a.nota.as_deref().expect("nota");
        assert!(nota.contains("Sucursales al día: Cupra, Seat."), "{nota}");
        assert!(nota.contains("Sucursales atrasadas: VW Comerciales."), "{nota}");
        let comerciales = a.sucursales.iter().find(|s| s.sucursal == "VW Comerciales").expect("sucursal");
        assert!(!comerciales.al_dia);
        assert_eq!(comerciales.ultimo_movimiento, None);
        let seat = a.sucursales.iter().find(|s| s.sucursal == "Seat").expect("sucursal");
        assert_eq!(seat.ultimo_movimiento, Some(esperada()));
    }

    #[test]
    fn fin_op_sin_sucursales_en_el_cubo_no_inventa_sucursales() {
        let filas = vec![FilaDeInventario { servidor: "A".into(), sucursal: None, fecha: "2026-12-15".into(), unidades: 2.0 }];
        let veredicto = informacion_actualizada_fin_op(&observar(&filas, &BTreeMap::new()), &[], esperada(), hoy(), &BTreeMap::new());
        let a = &veredicto.dms[0].servidores[0];
        assert!(a.sucursales.is_empty());
        assert!(!a.nota.as_deref().expect("nota").contains("Sucursales"));
    }

    #[test]
    fn fin_op_el_dms_y_el_cubo_promedian_y_el_sin_informacion_no_cuenta() {
        // DMS X: A (hoy, 10) y B (atrasado, 5) => 7.5. DMS Y: C (día anterior, sin programación, 5). Cubo: (7.5 + 5) / 2.
        // D no tiene movimientos en el mes en curso y no cuenta.
        let filas = vec![fila("A", "S", "2026-12-15", 1.0), fila("B", "S", "2026-12-01", 1.0), fila("C", "S", "2026-12-14", 1.0)];
        let dms = BTreeMap::from([
            ("A".to_string(), "X".to_string()),
            ("B".to_string(), "X".to_string()),
            ("C".to_string(), "Y".to_string()),
            ("D".to_string(), "Y".to_string()),
        ]);
        let observados = observar(&filas, &dms);
        let sin = servidores_sin_informacion(&observados, &dms);
        assert_eq!(sin.len(), 1);
        let veredicto = informacion_actualizada_fin_op(&observados, &sin, esperada(), hoy(), &BTreeMap::new());
        assert_eq!(veredicto.dms[0].calificacion, Some(7.5));
        assert_eq!(veredicto.dms[1].calificacion, Some(5.0));
        assert_eq!(veredicto.calificacion, 6.25);
        let d = veredicto.dms[1].servidores.iter().find(|s| s.servidor == "D").expect("D");
        assert_eq!(d.calificacion, None);
        assert!(d.nota.as_deref().expect("nota").contains("Sin movimientos de FechaFinOP"));
        assert!(veredicto.motivo.contains("1 con FechaFinOP de hoy (10)"), "{}", veredicto.motivo);
        assert!(veredicto.motivo.contains("1 servidor(es) sin movimientos"), "{}", veredicto.motivo);
    }

    // ── Ruta B ──

    fn entrada(fechas: &[&str]) -> VeredictoDeServidor {
        let veredicto = informacion_actualizada_entrada_inv(&servidor_con(fechas), &[], esperada(), hoy());
        assert_eq!(veredicto.dms[0].servidores[0].ruta, Ruta::FechaEntradaInv);
        veredicto.dms[0].servidores[0].clone()
    }

    fn nota_de_entrada(fechas: &[&str]) -> (f64, String) {
        let servidor = entrada(fechas);
        (servidor.calificacion.expect("calificado"), servidor.nota.expect("nota"))
    }

    #[test]
    fn entrada_el_dia_habil_anterior_vale_diez() {
        assert_eq!(nota_de_entrada(&["2026-12-14"]).0, 10.0);
        // Una fecha posterior (hoy) también llega.
        assert_eq!(nota_de_entrada(&["2026-11-30", "2026-12-15"]).0, 10.0);
    }

    #[test]
    fn entrada_una_sola_fecha_dentro_de_los_ultimos_siete_dias_habiles_vale_nueve() {
        // La ventana es 7, 8, 9, 10, 11, 12 y 14 (el 13 es domingo): basta una fecha, la máxima.
        assert_eq!(nota_de_entrada(&["2026-12-10"]).0, 9.0);
        assert_eq!(nota_de_entrada(&["2026-12-07"]).0, 9.0);
        // La máxima manda: 06 está fuera, pero 09 está dentro.
        assert_eq!(nota_de_entrada(&["2026-12-06", "2026-12-09"]).0, 9.0);
    }

    #[test]
    fn entrada_una_fecha_del_mes_en_curso_fuera_de_la_ventana_vale_ocho() {
        assert_eq!(nota_de_entrada(&["2026-12-06"]).0, 8.0);
        assert_eq!(nota_de_entrada(&["2026-12-02"]).0, 8.0);
        // El domingo 13 no es día hábil: no cae en la ventana, pero sí es del mes.
        assert_eq!(nota_de_entrada(&["2026-12-13"]).0, 8.0);
    }

    #[test]
    fn el_dia_1_el_mes_que_termino_sigue_siendo_el_mes_del_periodo() {
        let dia = |anio, mes, numero| NaiveDate::from_ymd_opt(anio, mes, numero).expect("fecha válida");
        let (hoy, esperada) = (dia(2027, 1, 1), dia(2026, 12, 30));
        assert!(matches!(escalon_de_ultima_fecha(dia(2026, 12, 5), esperada, hoy, &[]), Escalon::MesEnCurso));
        assert!(matches!(escalon_de_ultima_fecha(dia(2026, 11, 30), esperada, hoy, &[]), Escalon::MesAnterior));
    }

    #[test]
    fn entrada_el_mes_anterior_vale_siete() {
        assert_eq!(nota_de_entrada(&["2026-11-30"]).0, 7.0);
        assert_eq!(nota_de_entrada(&["2026-11-03", "2026-11-20"]).0, 7.0);
    }

    #[test]
    fn entrada_dos_meses_o_mas_valen_cinco() {
        assert_eq!(nota_de_entrada(&["2026-10-31"]).0, 5.0);
        assert_eq!(nota_de_entrada(&["2026-06-15"]).0, 5.0);
    }

    #[test]
    fn entrada_toma_la_fecha_maxima_del_servidor_entre_sus_sucursales() {
        let filas = vec![fila("A", "Norte", "2026-10-01", 2.0), fila("A", "Sur", "2026-12-14", 5.0)];
        let observados = observar(&filas, &BTreeMap::from([("A".to_string(), "X".to_string())]));
        let veredicto = informacion_actualizada_entrada_inv(&observados, &[], esperada(), hoy());
        let a = &veredicto.dms[0].servidores[0];
        assert_eq!(a.calificacion, Some(10.0));
        assert_eq!(a.ultimo_dia, Some(esperada()));
        assert_eq!(a.unidades, 5);
        let nota = a.nota.as_deref().expect("nota");
        assert!(nota.contains("Sucursales al día: Sur."), "{nota}");
        assert!(nota.contains("Norte (última fecha 2026/10/01)"), "{nota}");
    }

    #[test]
    fn entrada_las_notas_dicen_la_razon() {
        let (_, nota) = nota_de_entrada(&["2026-12-10"]);
        assert!(nota.contains("está dentro de los últimos 7 días hábiles (2026/12/05 a 2026/12/14)"), "{nota}");
        let (_, nota) = nota_de_entrada(&["2026-09-30"]);
        assert!(nota.contains("es 2026/09/30, hace 3 meses"), "{nota}");
    }

    #[test]
    fn entrada_el_dms_y_el_cubo_promedian() {
        // DMS X: 10 y 8 => 9. DMS Y: 5. El cubo es el promedio de los DMS: 7.
        let filas = vec![fila("A", "S", "2026-12-14", 1.0), fila("B", "S", "2026-12-02", 1.0), fila("C", "S", "2026-10-01", 1.0)];
        let dms = BTreeMap::from([
            ("A".to_string(), "X".to_string()),
            ("B".to_string(), "X".to_string()),
            ("C".to_string(), "Y".to_string()),
        ]);
        let veredicto = informacion_actualizada_entrada_inv(&observar(&filas, &dms), &[], esperada(), hoy());
        assert_eq!(veredicto.dms[0].calificacion, Some(9.0));
        assert_eq!(veredicto.dms[1].calificacion, Some(5.0));
        assert_eq!(veredicto.calificacion, 7.0);
        assert!(veredicto.motivo.contains("1 con su última Fecha Entrada Inventario en el día hábil anterior (10)"), "{}", veredicto.motivo);
    }

    // ── Comunes ──

    #[test]
    fn una_fecha_invalida_se_ignora_y_un_servidor_sin_dms_queda_en_sin_dms() {
        let filas = vec![fila("A", "Suc 1", "basura", 5.0), fila("A", "Suc 1", "2026-11-30", 5.0)];
        let observados = observar(&filas, &BTreeMap::new());
        assert_eq!(observados[0].sucursales[0].movimientos.len(), 1);
        let veredicto = informacion_actualizada_entrada_inv(&observados, &[], esperada(), hoy());
        assert_eq!(veredicto.dms[0].servidores[0].calificacion, Some(7.0));
        assert_eq!(veredicto.dms[0].dms, "(sin DMS)");
    }

    #[test]
    fn sin_servidores_vale_cero() {
        for veredicto in [
            informacion_actualizada_fin_op(&[], &[], esperada(), hoy(), &BTreeMap::new()),
            informacion_actualizada_entrada_inv(&[], &[], esperada(), hoy()),
        ] {
            assert_eq!(veredicto.calificacion, 0.0);
            assert!(veredicto.dms.is_empty());
        }
    }

    #[test]
    fn el_mismo_servidor_con_otra_mayuscula_no_sale_dos_veces() {
        let filas = vec![fila("MG METEPEC", "Suc", "2026-12-14", 1.0)];
        let dms = BTreeMap::from([
            ("MG METEPEC".to_string(), "BPRO".to_string()),
            ("MG Metepec".to_string(), "BPRO".to_string()),
        ]);
        let observados = observar(&filas, &dms);
        assert_eq!(observados[0].dms, "BPRO");
        assert!(servidores_sin_informacion(&observados, &dms).is_empty());
    }

    #[test]
    fn la_ruta_sigue_al_dms_y_la_forzada_manda() {
        assert_eq!(ruta_del_servidor("QUITER", true, None), Ruta::FechaEntradaInv);
        assert_eq!(ruta_del_servidor(" sia ", true, None), Ruta::FechaEntradaInv);
        assert_eq!(ruta_del_servidor("Integral", true, None), Ruta::FechaEntradaInv);
        assert_eq!(ruta_del_servidor("BPRO", true, None), Ruta::FechaFinOp);
        assert_eq!(ruta_del_servidor("BPRO", false, None), Ruta::FechaEntradaInv);
        assert_eq!(ruta_del_servidor("BPRO", true, Some(Ruta::FechaEntradaInv)), Ruta::FechaEntradaInv);
    }

    #[test]
    fn la_variable_forzada_solo_se_acepta_si_el_cubo_trae_el_campo() {
        assert_eq!(forzada_desde_env(None, true, true), Ok(None));
        assert_eq!(forzada_desde_env(Some(" FIN-OP "), true, true), Ok(Some(Ruta::FechaFinOp)));
        assert_eq!(forzada_desde_env(Some("entrada"), true, true), Ok(Some(Ruta::FechaEntradaInv)));
        assert!(forzada_desde_env(Some("fin-op"), false, true).is_err());
        assert!(forzada_desde_env(Some("entrada"), true, false).is_err());
        assert!(forzada_desde_env(Some("otra"), true, true).is_err());
        assert!(forzada_desde_env(None, false, false).is_err());
    }

    #[test]
    fn cada_servidor_se_califica_con_la_ruta_de_su_dms() {
        // BPRO va por FechaFinOP (hoy, 10); QUITER por Fecha Entrada Inventario (2026/11/30, mes anterior, 7).
        let filas = vec![
            FilaDeInventario { servidor: "A".into(), sucursal: None, fecha: "2026-12-15".into(), unidades: 1.0 },
            FilaDeInventario { servidor: "B".into(), sucursal: None, fecha: "2026-11-30".into(), unidades: 1.0 },
        ];
        let dms = BTreeMap::from([("A".to_string(), "BPRO".to_string()), ("B".to_string(), "QUITER".to_string())]);
        let observados = observar(&filas, &dms);
        let veredicto = informacion_actualizada(&observados, &[], esperada(), hoy(), &BTreeMap::new(), |_, dms| {
            ruta_del_servidor(dms, true, None)
        });
        let servidores: Vec<&VeredictoDeServidor> = veredicto.dms.iter().flat_map(|d| d.servidores.iter()).collect();
        let a = servidores.iter().find(|s| s.servidor == "A").expect("A");
        let b = servidores.iter().find(|s| s.servidor == "B").expect("B");
        assert_eq!(a.ruta, Ruta::FechaFinOp);
        assert_eq!(a.escalon, Some(Escalon::FinOpHoy));
        assert_eq!(b.ruta, Ruta::FechaEntradaInv);
        assert_eq!(b.escalon, Some(Escalon::MesAnterior));
        assert_eq!(veredicto.calificacion, 8.5);
        assert!(veredicto.motivo.contains("1 con FechaFinOP de hoy (10)"), "{}", veredicto.motivo);
        assert!(veredicto.motivo.contains("1 con su última fecha el mes anterior (7)"), "{}", veredicto.motivo);
    }
}
