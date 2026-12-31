//! Cubo «Finanzas» (slug `finanzas`, clave 30021 en Plasencia II).
//!
//! Criterios conectados (ver `evaluar_finanzas` en `main.rs`), en el orden en que los dio el usuario:
//! - `homologacion`: Compañía y Sucursal llenas con sus subatributos.
//! - `signos`: «Información negativa o positiva»: los saldos deben concordar con su signo.
//! - `nulos`: Nulls o *NA (Agrupadores Nivel 1 a 4, Rubro, Rubro Global, Reporte, Área de Negocio, …).
//! - `formateo_default`: Formato de datos (más Cuenta Contable y sus Niveles llenos obligatoriamente).
//! - `consideraciones`: no son criterios de calificación del usuario sino consideraciones del modelo del cubo: Cuentas por
//!   mapear, Balanceo de finanzas y Saldo mensual = Saldo final. Salen en el JSON con los nombres del frontend.
//!
//! Información actualizada usa FechaFinOP (`informacion_fin_op`, se califica en `main.rs`). No lleva Prefijos: el usuario no los
//! pidió para este cubo.
//!
//! El cubo guarda una foto por mes (el `dia` es el día 1 de cada mes) y los saldos son acumulados del año:
//! `saldo-final` = `saldo-inicial` + `saldo-mensual`. Cada criterio revisa el **mes más reciente que tenga datos**
//! (el mes en curso si ya se cargó) y las notas dicen cuál fue.

pub mod consideraciones;
pub mod formateo_default;
pub mod homologacion;
pub mod nulos;
pub mod signos;

use std::collections::BTreeMap;

use chrono::{Datelike, NaiveDate};
use reqwest::Client;

use crate::artus::{INDICADOR_DE_FINANZAS, INDICADOR_DE_SALDO_INICIAL, INDICADOR_DE_SALDO_MENSUAL};
use crate::objetivo_autos::homologacion::{dms_de_servidor, promedio};

/// Dimensiones de tiempo del cubo: no son de texto y no se revisan en Nulls ni en Formato de datos.
pub const DIMENSIONES_DE_TIEMPO: [&str; 19] = [
    "dia",
    "mes",
    "ano",
    "trimestre",
    "semana",
    "mes-letra",
    "mes-nombre-largo",
    "mes-letra-anio",
    "mes-nombre-corto",
    "mes-corto",
    "mes-actual",
    "fecha-trim",
    "solo-semana",
    "solo-trimestre",
    "solo-mes",
    "nombre-mes",
    "nombre-largo-mes",
    "calendario-4-4-5",
    "calendario-5-4-4",
];

/// Una fila del cubo: un mes de una compañía, reporte y rubro, con sus tres saldos.
#[derive(Debug, Clone)]
pub struct FilaDeSaldos {
    pub servidor: String,
    pub compania: Option<String>,
    pub reporte: Option<String>,
    pub rubro: Option<String>,
    /// `AAAA/MM`.
    pub mes: String,
    pub inicial: f64,
    pub mensual: f64,
    pub final_del_mes: f64,
}

impl FilaDeSaldos {
    /// `true` si la fila tiene algún saldo distinto de 0 (las de puros ceros no son información).
    fn tiene_saldo(&self) -> bool {
        [self.inicial, self.mensual, self.final_del_mes].iter().any(|saldo| saldo.abs() > 0.005)
    }
}

/// El primer día de un mes `AAAA/MM`.
pub fn primer_dia_del_mes_de(mes: &str) -> Option<NaiveDate> {
    let (anio, numero) = mes.split_once('/')?;
    NaiveDate::from_ymd_opt(anio.trim().parse().ok()?, numero.trim().parse().ok()?, 1)
}

/// Desde cuándo se lee el cubo: el primer día del año, o del año anterior en enero y febrero (cuando el mes en curso puede no
/// estar cargado todavía y el último mes con datos es del año pasado).
pub fn inicio_de_la_lectura(hoy: NaiveDate) -> NaiveDate {
    let anio = if hoy.month() <= 2 { hoy.year() - 1 } else { hoy.year() };
    NaiveDate::from_ymd_opt(anio, 1, 1).unwrap_or(hoy)
}

/// La ventana de fechas que cubre el mes `AAAA/MM`: del día 1 al último día del mes (o a `hoy` si es el mes en curso). El cubo
/// guarda una foto por mes, con `dia` = día 1.
pub fn ventana_del_mes(mes: &str, hoy: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
    let primero = primer_dia_del_mes_de(mes)?;
    let siguiente = if primero.month() == 12 {
        NaiveDate::from_ymd_opt(primero.year() + 1, 1, 1)?
    } else {
        NaiveDate::from_ymd_opt(primero.year(), primero.month() + 1, 1)?
    };
    let ultimo = siguiente.pred_opt()?;
    Some((primero, ultimo.min(hoy).max(primero)))
}

/// Lee de Artus los tres saldos (final, mensual e inicial) por servidor, compañía, reporte, rubro y mes, en una sola
/// lectura. Devuelve también si la lectura quedó completa. Las filas con los tres saldos en 0 se descartan.
#[allow(clippy::too_many_arguments)]
pub async fn leer_saldos(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<FilaDeSaldos>, bool), String> {
    let dimensiones = [dimension_de_servidor, "companias", "reporte", "rubro", "mes"];
    let lectura = crate::lectura::leer_completa_multi(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        &[INDICADOR_DE_FINANZAS, INDICADOR_DE_SALDO_MENSUAL, INDICADOR_DE_SALDO_INICIAL],
        &[],
        &dimensiones,
        desde,
        hasta,
    )
    .await?;
    let completa = lectura.completa;
    let filas = lectura
        .filas
        .into_iter()
        .map(|fila| FilaDeSaldos {
            servidor: fila.valores.first().cloned().flatten().unwrap_or_else(|| "(sin servidor)".to_string()),
            compania: fila.valores.get(1).cloned().flatten(),
            reporte: fila.valores.get(2).cloned().flatten(),
            rubro: fila.valores.get(3).cloned().flatten(),
            mes: fila.valores.get(4).cloned().flatten().unwrap_or_default(),
            final_del_mes: fila.unidades,
            mensual: fila.mas.first().copied().unwrap_or(0.0),
            inicial: fila.mas.get(1).copied().unwrap_or(0.0),
        })
        .filter(FilaDeSaldos::tiene_saldo)
        .collect();
    Ok((filas, completa))
}

/// El mes más reciente con datos de todo el cubo (`AAAA/MM`).
pub fn mes_mas_reciente(filas: &[FilaDeSaldos]) -> Option<String> {
    filas.iter().map(|fila| fila.mes.as_str()).filter(|mes| !mes.is_empty()).max().map(str::to_string)
}

/// Las filas de cada servidor, con el mes más reciente que tiene datos ese servidor.
pub fn por_servidor(filas: &[FilaDeSaldos]) -> BTreeMap<&str, (String, Vec<&FilaDeSaldos>)> {
    let mut agrupadas: BTreeMap<&str, Vec<&FilaDeSaldos>> = BTreeMap::new();
    for fila in filas {
        agrupadas.entry(fila.servidor.as_str()).or_default().push(fila);
    }
    agrupadas
        .into_iter()
        .filter_map(|(servidor, filas)| {
            let mes = filas.iter().map(|fila| fila.mes.as_str()).filter(|mes| !mes.is_empty()).max()?.to_string();
            Some((servidor, (mes, filas)))
        })
        .collect()
}

/// Lo que un criterio de Finanzas dice de un servidor.
#[derive(Debug, Clone)]
pub struct ResultadoDeServidor {
    pub servidor: String,
    pub calificacion: f64,
    pub nota: String,
    /// Cuántos elementos se revisaron en el servidor (rubros, cuentas, compañías…).
    pub revisados: i64,
}

#[derive(Debug, Clone)]
pub struct ResultadoDeDms {
    pub dms: String,
    pub calificacion: Option<f64>,
    pub servidores: Vec<ResultadoDeServidor>,
}

/// Resultado de un criterio: promedio de los DMS con nota (`None` si ninguno tiene).
#[derive(Debug, Clone)]
pub struct Resultado {
    pub calificacion: Option<f64>,
    pub dms: Vec<ResultadoDeDms>,
    pub motivo: String,
}

/// Junta los resultados de los servidores en DMS (promedio de sus servidores) y cubo (promedio de sus DMS).
pub fn armar(
    por_servidor: Vec<ResultadoDeServidor>,
    dms_de: &BTreeMap<String, String>,
    motivo_sin_datos: &str,
    resumen: &str,
) -> Resultado {
    let mut por_dms: BTreeMap<String, Vec<ResultadoDeServidor>> = BTreeMap::new();
    for servidor in por_servidor {
        por_dms.entry(dms_de_servidor(dms_de, &servidor.servidor)).or_default().push(servidor);
    }
    let dms: Vec<ResultadoDeDms> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let notas: Vec<f64> = servidores.iter().map(|servidor| servidor.calificacion).collect();
            ResultadoDeDms { dms: nombre, calificacion: Some(promedio(&notas)), servidores }
        })
        .collect();
    let notas_de_dms: Vec<f64> = dms.iter().filter_map(|d| d.calificacion).collect();
    if notas_de_dms.is_empty() {
        return Resultado { calificacion: None, dms, motivo: motivo_sin_datos.to_string() };
    }
    let motivo = format!("{resumen} Promedio de {} DMS con nota.", notas_de_dms.len());
    Resultado { calificacion: Some(promedio(&notas_de_dms)), dms, motivo }
}

/// Redondea al entero más cercano (la mitad sube) y lo deja entre 0 y 10.
pub fn redondear(nota: f64) -> f64 {
    (nota + 0.5).floor().clamp(0.0, 10.0)
}

/// Un importe con comas y dos decimales: `-1,234,567.89`.
pub fn dinero(valor: f64) -> String {
    let texto = format!("{:.2}", valor.abs());
    let (entero, decimales) = texto.split_once('.').unwrap_or((texto.as_str(), "00"));
    let mut con_comas = String::new();
    for (posicion, caracter) in entero.chars().enumerate() {
        if posicion > 0 && (entero.len() - posicion) % 3 == 0 {
            con_comas.push(',');
        }
        con_comas.push(caracter);
    }
    let signo = if valor < 0.0 && (con_comas != "0" || decimales != "00") { "-" } else { "" };
    format!("{signo}{con_comas}.{decimales}")
}

/// Las primeras `maximo` frases unidas con «; » y, si hay más, «… y N más».
pub fn limitar(frases: &[String], maximo: usize) -> String {
    let mut texto = frases.iter().take(maximo).cloned().collect::<Vec<_>>().join("; ");
    if frases.len() > maximo {
        texto.push_str(&format!("; … y {} más", frases.len() - maximo));
    }
    texto
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_dinero_lleva_comas_y_signo() {
        assert_eq!(dinero(1234567.891), "1,234,567.89");
        assert_eq!(dinero(-3727294.62), "-3,727,294.62");
        assert_eq!(dinero(0.0), "0.00");
        assert_eq!(dinero(-0.001), "0.00");
        assert_eq!(dinero(999.0), "999.00");
    }

    #[test]
    fn el_mes_se_convierte_en_su_primer_dia() {
        assert_eq!(primer_dia_del_mes_de("2026/12"), NaiveDate::from_ymd_opt(2026, 12, 1));
        assert_eq!(primer_dia_del_mes_de("sin mes"), None);
    }

    #[test]
    fn la_ventana_del_mes_llega_al_ultimo_dia_o_a_hoy() {
        let hoy = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap();
        assert_eq!(
            ventana_del_mes("2026/12", hoy),
            Some((NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(), hoy))
        );
        assert_eq!(
            ventana_del_mes("2026/11", hoy),
            Some((NaiveDate::from_ymd_opt(2026, 11, 1).unwrap(), NaiveDate::from_ymd_opt(2026, 11, 30).unwrap()))
        );
        assert_eq!(ventana_del_mes("raro", hoy), None);
    }

    #[test]
    fn en_enero_y_febrero_se_lee_desde_el_anio_anterior() {
        assert_eq!(inicio_de_la_lectura(NaiveDate::from_ymd_opt(2027, 1, 5).unwrap()), NaiveDate::from_ymd_opt(2026, 1, 1).unwrap());
        assert_eq!(inicio_de_la_lectura(NaiveDate::from_ymd_opt(2026, 12, 17).unwrap()), NaiveDate::from_ymd_opt(2026, 1, 1).unwrap());
    }

    #[test]
    fn la_mitad_sube_y_se_acota() {
        assert_eq!(redondear(8.5), 9.0);
        assert_eq!(redondear(8.49), 8.0);
        assert_eq!(redondear(10.4), 10.0);
        assert_eq!(redondear(-1.0), 0.0);
    }

    #[test]
    fn se_limitan_las_frases() {
        let frases: Vec<String> = (1..=4).map(|n| format!("f{n}")).collect();
        assert_eq!(limitar(&frases, 2), "f1; f2; … y 2 más");
        assert_eq!(limitar(&frases, 9), "f1; f2; f3; f4");
    }
}
