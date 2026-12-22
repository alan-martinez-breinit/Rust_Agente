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
use crate::salida::Nota;
use crate::inventario_autos::homologacion::{Regla, incumple};
use crate::objetivo_autos::homologacion::{DmsObjetivo, Examen, Pregunta, ServidorObjetivo, Veredicto, dms_de_servidor, mostrar, promedio};

const SIN_SERVIDOR: &str = "(sin servidor)";
/// Puntos de la pregunta 2.1 (todo el examen).
pub const PUNTOS_2_1: f64 = 10.0;

/// Dimensiones que se leen, en orden: Compañía y Sucursal. El servidor va antes, en la lectura.
pub const DIMENSIONES: [&str; 2] = ["companias", "sucursal"];

/// Cuáles de [`DIMENSIONES`] trae el cubo de un cliente. Lo que no trae no se lee ni se califica: el examen se hace con lo
/// que sí hay y se reescala a 10.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Presentes {
    pub companias: bool,
    pub sucursal: bool,
}

impl Presentes {
    pub const TODAS: Presentes = Presentes { companias: true, sucursal: true };

    /// Las dimensiones que trae el cubo, con el nombre que le da cada cliente (ver `artus::slug_en_cubo`).
    pub fn del_cubo(dimensiones: &[String]) -> Presentes {
        let faltan = crate::artus::dimensiones_que_faltan(&DIMENSIONES, dimensiones);
        let esta = |canonica: &str| !faltan.iter().any(|f| f == canonica);
        Presentes { companias: esta(DIMENSIONES[0]), sucursal: esta(DIMENSIONES[1]) }
    }

    /// `false` si el cubo no trae ninguna: no hay nada que calificar.
    pub fn alguna(&self) -> bool {
        self.companias || self.sucursal
    }

    /// Los nombres de lo que el cubo no trae.
    pub fn faltantes(&self) -> Vec<&'static str> {
        let mut faltan = Vec::new();
        if !self.companias {
            faltan.push("Compañía");
        }
        if !self.sucursal {
            faltan.push("Sucursal");
        }
        faltan
    }

    /// Las columnas que se leen después del servidor, en orden.
    pub fn a_leer(&self) -> Vec<&'static str> {
        DIMENSIONES.iter().zip([self.companias, self.sucursal]).filter(|(_, presente)| *presente).map(|(slug, _)| *slug).collect()
    }

    /// Reparte los valores leídos (servidor primero, luego solo las dimensiones presentes) en (Compañía, Sucursal).
    pub fn repartir(&self, valores: &[Option<String>]) -> (Option<String>, Option<String>) {
        let mut posicion = 1;
        let mut siguiente = |presente: bool| {
            if !presente {
                return None;
            }
            let valor = valores.get(posicion).cloned().flatten();
            posicion += 1;
            valor
        };
        let companias = siguiente(self.companias);
        let sucursal = siguiente(self.sucursal);
        (companias, sucursal)
    }
}

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Examen de 1 pregunta y 10 puntos por DMS. 2.1: Compañía y Sucursal llenas con sus subatributos (5 cada una; vacío, NULL o NA la pierde). Si el cubo no trae una de las dos, esa no se califica y la otra vale los 10 puntos. Si todo cumple vale 10; con un solo punto mal o faltante vale 5 automáticamente (no hay puntos intermedios); el cubo promedia sus DMS.";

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
    presentes: Presentes,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<Fila>, bool), String> {
    filas_con_indicador(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        INDICADOR_DE_OBJETIVO_SERVICIO,
        dimension_de_servidor,
        presentes,
        desde,
        hasta,
    )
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
    presentes: Presentes,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<Fila>, bool), String> {
    let mut dimensiones = vec![dimension_de_servidor];
    dimensiones.extend(presentes.a_leer());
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
        .map(|fila| {
            let (companias, sucursal) = presentes.repartir(&fila.valores);
            Fila {
                servidor: fila.valores.first().cloned().flatten().unwrap_or_else(|| SIN_SERVIDOR.to_string()),
                companias,
                sucursal,
            }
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
pub fn examen(filas: &[&Fila], presentes: Presentes) -> Option<Examen> {
    if filas.is_empty() || !presentes.alguna() {
        return None;
    }

    // 2.1: Compañía y Sucursal, cada una vale la mitad y se pierde si alguna fila falla. Lo que el cubo no trae no se
    // califica: la que sí está vale los 10 puntos.
    let presentes_n = [presentes.companias, presentes.sucursal].iter().filter(|p| **p).count() as f64;
    let mitad = PUNTOS_2_1 / presentes_n;
    let mut preguntas = Vec::new();
    for (nombre, valor_de, presente) in [
        ("Compañía", companias as fn(&Fila) -> Option<&str>, presentes.companias),
        ("Sucursal", sucursal as fn(&Fila) -> Option<&str>, presentes.sucursal),
    ] {
        if !presente {
            continue;
        }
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
    // Un solo punto mal o faltante deja el examen en 5; con todos los puntos es 10.
    let perfecto = preguntas.iter().all(|p| (p.valor - p.ganado).abs() < 1e-9);
    let calificacion = if perfecto { 10.0 } else { 5.0 };

    let nombres: Vec<&str> = preguntas.iter().map(|p| p.nombre).collect();
    let mut partes = vec![format!("2.1 {}: gana {:.1} de {PUNTOS_2_1:.0}.", nombres.join(" y "), Nota(total))];
    let ausentes = presentes.faltantes();
    if !ausentes.is_empty() {
        partes.push(format!("El cubo no trae {}: no se califica y el examen vale los 10 puntos con lo que sí trae.", ausentes.join(", ")));
    }
    let detalle: Vec<String> = preguntas.iter().flat_map(|p| p.detalle.clone()).collect();
    if !detalle.is_empty() {
        partes.push(format!("Falla en: {}.", detalle.join("; ")));
    }
    if !perfecto {
        partes.push("Con un punto mal o faltante la calificación es 5.".to_string());
    }
    partes.push(format!("Total {:.2}, calificación {:.0}.", Nota(total), Nota(calificacion)));

    Some(Examen { calificacion, filas: filas.len(), preguntas, motivo: partes.join(" ") })
}

/// Califica la homologación de Objetivos Servicio por DMS y cubo. `dms_de` lleva servidor → DMS.
pub fn homologacion(filas: &[Fila], dms_de: &BTreeMap<String, String>) -> Veredicto {
    homologacion_de("Objetivos Servicio", filas, dms_de, Presentes::TODAS)
}

/// Lo mismo que [`homologacion`] para el cubo que se diga (Lealtad Predictivo usa el mismo examen) y las dimensiones que
/// ese cliente sí trae.
pub fn homologacion_de(cubo: &str, filas: &[Fila], dms_de: &BTreeMap<String, String>, presentes: Presentes) -> Veredicto {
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
                .map(|(servidor, del_servidor)| ServidorObjetivo { servidor: servidor.to_string(), examen: examen(&del_servidor, presentes) })
                .collect();
            DmsObjetivo { dms: nombre, examen: examen(&del_dms, presentes), servidores }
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
    fn un_na_o_un_vacio_en_las_dos_vale_cinco() {
        let filas = vec![fila("A", Some("NA"), Some("  "))];
        let examen = homologacion(&filas, &dms()).dms[0].examen.clone().expect("examen");
        assert_eq!(examen.calificacion, 5.0);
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

    #[test]
    fn sin_sucursal_se_ignora_y_la_compania_vale_diez() {
        let presentes = Presentes { companias: true, sucursal: false };
        let filas = vec![fila("A", Some("X"), None)];
        let veredicto = homologacion_de("Objetivos Servicio", &filas, &dms(), presentes);
        assert_eq!(veredicto.calificacion, Some(10.0));
        let examen = veredicto.dms[0].examen.clone().expect("examen");
        assert!(examen.motivo.contains("El cubo no trae Sucursal"), "{}", examen.motivo);
    }

    #[test]
    fn sin_sucursal_una_compania_vacia_vale_cinco() {
        let presentes = Presentes { companias: true, sucursal: false };
        let filas = vec![fila("A", None, None)];
        assert_eq!(homologacion_de("Objetivos Servicio", &filas, &dms(), presentes).calificacion, Some(5.0));
    }

    #[test]
    fn el_reparto_salta_las_columnas_que_no_se_leyeron() {
        let presentes = Presentes { companias: false, sucursal: true };
        let valores = vec![Some("srv".to_string()), Some("Matriz".to_string())];
        assert_eq!(presentes.repartir(&valores), (None, Some("Matriz".to_string())));
    }
}
