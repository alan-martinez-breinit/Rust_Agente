//! Criterio de homologación del cubo «Objetivos Servicio» (skill `Objetivos_Servicio/2-homologacion` y la global
//! `Global/2-homologacion`).
//!
//! Es un examen de 1 pregunta y 10 puntos **por DMS**: cada DMS es una evaluación aparte y el cubo promedia sus DMS.
//! - **2.1 Compañía y Sucursal llenas con sus subatributos** (10 puntos, 5 cada una): cada campo gana su mitad si ninguna
//!   fila lo trae vacío, nulo, «NULL» o «NA»; si alguna falla, la pierde.
//!
//! La calificación del DMS es la suma redondeada al entero más cercano (la mitad sube): 10, 5 o 0. El examen de cada
//! servidor usa sus propias filas y es solo informativo: el DMS no promedia servidores. Sin filas, el DMS queda sin nota.
//! A diferencia de Objetivos Autos, este cubo no trae Tipo de venta «Intercambio» ni se revisa Tipo de venta aquí (el
//! Tipo Venta Serv/Mostrador se revisa en Nulls y Formateo de datos). Los subatributos de Compañía y Sucursal no se
//! pueden leer por la API, así que se revisa que el campo no venga vacío (la skill global lo permite y pide anotarlo).
//!
//! Reutiliza los tipos del examen de Objetivos Autos (`objetivo_autos::homologacion`). Esta parte es pura: recibe las
//! filas ya leídas.

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use reqwest::Client;

use crate::artus::INDICADOR_DE_OBJETIVO_SERVICIO;
use crate::inventario_autos::homologacion::{Regla, incumple};
use crate::objetivo_autos::homologacion::{DmsObjetivo, Examen, Pregunta, ServidorObjetivo, Veredicto, dms_de_servidor, mostrar, promedio};

const SIN_SERVIDOR: &str = "(sin servidor)";
/// Puntos de la pregunta 2.1 (todo el examen).
pub const PUNTOS_2_1: f64 = 10.0;

/// Dimensiones que se leen, en orden: Compañía y Sucursal. El servidor va antes, en la lectura.
pub const DIMENSIONES: [&str; 2] = ["companias", "sucursal"];

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Examen de 1 pregunta y 10 puntos por DMS. 2.1: Compañía y Sucursal llenas con sus subatributos (5 cada una; vacío, NULL o NA la pierde). La suma se redondea al entero más cercano; el cubo promedia sus DMS.";

/// Una fila de la lectura: el servidor y los valores de cada dimensión (`None` si vino nulo).
#[derive(Debug, Clone)]
pub struct Fila {
    pub servidor: String,
    pub companias: Option<String>,
    pub sucursal: Option<String>,
}

/// Filas del cubo «Objetivos Servicio» del periodo, con servidor, Compañía y Sucursal. Devuelve también si la lectura
/// quedó completa.
pub async fn filas(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<Fila>, bool), String> {
    filas_con_indicador(http, direccion_api, token, clave_del_cubo, INDICADOR_DE_OBJETIVO_SERVICIO, dimension_de_servidor, desde, hasta)
        .await
}

/// Igual que [`filas`] con el indicador que se indique: Lealtad Predictivo usa el mismo examen con `cantidad-de-vins`.
#[allow(clippy::too_many_arguments)]
pub async fn filas_con_indicador(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    indicador: &str,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<Fila>, bool), String> {
    let dimensiones = [dimension_de_servidor, DIMENSIONES[0], DIMENSIONES[1]];
    let lectura = crate::lectura::leer_completa_con_indicador(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        indicador,
        &dimensiones,
        desde,
        hasta,
    )
    .await?;
    let completa = lectura.completa;
    let filas = lectura
        .filas
        .into_iter()
        .map(|fila| Fila {
            servidor: fila.valores.first().cloned().flatten().unwrap_or_else(|| SIN_SERVIDOR.to_string()),
            companias: fila.valores.get(1).cloned().flatten(),
            sucursal: fila.valores.get(2).cloned().flatten(),
        })
        .collect();
    Ok((filas, completa))
}

fn companias(fila: &Fila) -> Option<&str> {
    fila.companias.as_deref()
}

fn sucursal(fila: &Fila) -> Option<&str> {
    fila.sucursal.as_deref()
}

/// Califica el examen sobre estas filas. `None` si no hay ninguna.
pub fn examen(filas: &[&Fila]) -> Option<Examen> {
    if filas.is_empty() {
        return None;
    }

    // 2.1: Compañía y Sucursal, cada una vale la mitad y se pierde si alguna fila falla.
    let mitad = PUNTOS_2_1 / 2.0;
    let mut preguntas = Vec::new();
    for (nombre, valor_de) in [("Compañía", companias as fn(&Fila) -> Option<&str>), ("Sucursal", sucursal as fn(&Fila) -> Option<&str>)] {
        let malas: Vec<String> =
            filas.iter().filter(|fila| incumple(Regla::Llena, valor_de(fila))).map(|fila| mostrar(valor_de(fila))).collect();
        let mut detalle = Vec::new();
        let ganado = if malas.is_empty() {
            mitad
        } else {
            let distintos: BTreeSet<&str> = malas.iter().map(String::as_str).collect();
            detalle.push(format!(
                "{nombre}: {} de {} filas no cumplen ({})",
                malas.len(),
                filas.len(),
                distintos.into_iter().collect::<Vec<_>>().join(", ")
            ));
            0.0
        };
        preguntas.push(Pregunta { nombre, valor: mitad, ganado, detalle });
    }
    let total: f64 = preguntas.iter().map(|p| p.ganado).sum();
    let calificacion = ((total + 0.5).floor()).clamp(0.0, 10.0);

    let mut partes = vec![format!("2.1 Compañía y Sucursal: gana {total:.1} de {PUNTOS_2_1:.0}.")];
    let detalle: Vec<String> = preguntas.iter().flat_map(|p| p.detalle.clone()).collect();
    if !detalle.is_empty() {
        partes.push(format!("Falla en: {}.", detalle.join("; ")));
    }
    partes.push(format!("Total {total:.2}, calificación {calificacion:.0}."));

    Some(Examen { calificacion, filas: filas.len(), preguntas, motivo: partes.join(" ") })
}

/// Califica la homologación de Objetivos Servicio por DMS y cubo. `dms_de` lleva servidor → DMS.
pub fn homologacion(filas: &[Fila], dms_de: &BTreeMap<String, String>) -> Veredicto {
    homologacion_de("Objetivos Servicio", filas, dms_de)
}

/// Lo mismo que [`homologacion`] para el cubo que se diga (Lealtad Predictivo usa el mismo examen).
pub fn homologacion_de(cubo: &str, filas: &[Fila], dms_de: &BTreeMap<String, String>) -> Veredicto {
    let mut por_dms: BTreeMap<String, Vec<&Fila>> = BTreeMap::new();
    for fila in filas {
        por_dms.entry(dms_de_servidor(dms_de, &fila.servidor)).or_default().push(fila);
    }

    let dms: Vec<DmsObjetivo> = por_dms
        .into_iter()
        .map(|(nombre, del_dms)| {
            let mut por_servidor: BTreeMap<&str, Vec<&Fila>> = BTreeMap::new();
            for fila in &del_dms {
                por_servidor.entry(fila.servidor.as_str()).or_default().push(fila);
            }
            let servidores = por_servidor
                .into_iter()
                .map(|(servidor, del_servidor)| ServidorObjetivo { servidor: servidor.to_string(), examen: examen(&del_servidor) })
                .collect();
            DmsObjetivo { dms: nombre, examen: examen(&del_dms), servidores }
        })
        .collect();

    let calificaciones: Vec<f64> = dms.iter().filter_map(|d| d.examen.as_ref().map(|e| e.calificacion)).collect();
    if calificaciones.is_empty() {
        return Veredicto {
            calificacion: None,
            dms,
            motivo: format!("Sin filas de {cubo} que evaluar (no hay datos en el periodo)."),
        };
    }
    let calificacion = promedio(&calificaciones);
    let motivo = format!(
        "Promedio de {} DMS con nota; cada DMS se califica con su examen sobre todas sus filas.",
        calificaciones.len()
    );
    Veredicto { calificacion: Some(calificacion), dms, motivo }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn fila(servidor: &str, companias: Option<&str>, sucursal: Option<&str>) -> Fila {
        Fila { servidor: servidor.to_string(), companias: companias.map(str::to_string), sucursal: sucursal.map(str::to_string) }
    }

    fn dms() -> BTreeMap<String, String> {
        BTreeMap::from([("A".to_string(), "BPRO".to_string()), ("B".to_string(), "BPRO".to_string())])
    }

    #[test]
    fn compania_y_sucursal_llenas_valen_diez() {
        let filas = vec![fila("A", Some("Plasencia SA"), Some("Matriz")), fila("A", Some("Plasencia SA"), Some("Norte"))];
        let veredicto = homologacion(&filas, &dms());
        assert_eq!(veredicto.calificacion, Some(10.0));
        assert_eq!(veredicto.dms[0].examen.as_ref().map(|e| e.calificacion), Some(10.0));
    }

    #[test]
    fn una_compania_vacia_pierde_su_mitad() {
        let filas = vec![fila("A", None, Some("Matriz"))];
        let examen = homologacion(&filas, &dms()).dms[0].examen.clone().expect("examen");
        assert_eq!(examen.calificacion, 5.0);
        assert!(examen.motivo.contains("Compañía: 1 de 1 filas no cumplen"), "{}", examen.motivo);
    }

    #[test]
    fn un_na_o_un_vacio_en_las_dos_vale_cero() {
        let filas = vec![fila("A", Some("NA"), Some("  "))];
        let examen = homologacion(&filas, &dms()).dms[0].examen.clone().expect("examen");
        assert_eq!(examen.calificacion, 0.0);
    }

    #[test]
    fn el_servidor_es_informativo_y_el_dms_usa_todas_sus_filas() {
        // A está bien y B trae la sucursal vacía: el DMS (A + B) pierde la mitad.
        let filas = vec![fila("A", Some("X"), Some("Y")), fila("B", Some("X"), None)];
        let veredicto = homologacion(&filas, &dms());
        assert_eq!(veredicto.dms.len(), 1);
        assert_eq!(veredicto.dms[0].examen.as_ref().map(|e| e.calificacion), Some(5.0));
        let por_servidor: Vec<Option<f64>> =
            veredicto.dms[0].servidores.iter().map(|s| s.examen.as_ref().map(|e| e.calificacion)).collect();
        assert_eq!(por_servidor, vec![Some(10.0), Some(5.0)]);
    }

    #[test]
    fn el_cubo_promedia_sus_dms() {
        let dms = BTreeMap::from([("A".to_string(), "BPRO".to_string()), ("B".to_string(), "TXT".to_string())]);
        let filas = vec![fila("A", Some("X"), Some("Y")), fila("B", None, Some("Y"))];
        // BPRO: 10. TXT: 5. Cubo: 7.5.
        let veredicto = homologacion(&filas, &dms);
        assert_eq!(veredicto.calificacion, Some(7.5));
    }

    #[test]
    fn sin_filas_no_hay_nota() {
        let veredicto = homologacion(&[], &dms());
        assert_eq!(veredicto.calificacion, None);
    }
}
