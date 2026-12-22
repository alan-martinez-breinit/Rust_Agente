//! Criterio de homologación del cubo «Objetivos Autos» (skill `Objetivos_Autos/2-homologacion` y la global
//! `Global/2-homologacion`).
//!
//! Es un examen de 10 puntos **por DMS**: cada DMS es una evaluación aparte y el cubo promedia sus DMS. Antes de revisar
//! cualquier campo se excluyen las filas con Tipo de venta «Intercambio».
//! - **2.1 Compañía y Sucursal llenas con sus subatributos** (5 puntos, 2.5 cada una): gana su mitad si ninguna fila tiene
//!   vacío, nulo, «NULL» o «NA»; si alguna falla, la pierde.
//! - **2.2 Tipo de venta solo Flotilla o Menudeo** (5 puntos): gana 5 × (valores válidos / valores distintos). Vacío y
//!   «NA» cuentan como un valor más, y cualquier otro valor es error.
//!
//! La calificación del DMS es la suma redondeada al entero más cercano (la mitad sube). El examen de cada servidor usa
//! sus propias filas y es solo informativo: el DMS no promedia servidores. Sin filas que evaluar, el DMS queda sin nota.
//!
//! Esta parte es pura: recibe las filas ya leídas.

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use reqwest::Client;

use crate::artus::INDICADOR_DE_OBJETIVO_UDS;
use crate::backend::normalizar;
use crate::salida::Nota;
use crate::inventario_autos::homologacion::{Regla, incumple};

const SIN_SERVIDOR: &str = "(sin servidor)";
const SIN_DMS: &str = "(sin DMS)";
const VACIO: &str = "(vacío)";
const TIPO_EXCLUIDO: &str = "Intercambio";
/// Puntos de la pregunta 2.1 (Compañía y Sucursal) y de la 2.2 (Tipo de venta).
pub const PUNTOS_2_1: f64 = 5.0;
pub const PUNTOS_2_2: f64 = 5.0;
/// Los únicos valores de Tipo de venta que cuentan como válidos.
pub const VALORES_PERMITIDOS: [&str; 2] = ["Flotilla", "Menudeo"];

/// Dimensiones que se leen, en orden: Compañía, Sucursal y Tipo de venta. El servidor va antes, en la lectura.
pub const DIMENSIONES: [&str; 3] = ["companias", "sucursal", "tipo-de-venta"];

/// Cuáles de [`DIMENSIONES`] trae el cubo de un cliente. Lo que no trae no se lee ni se califica: el examen se hace con lo
/// que sí hay y se reescala a 10 (igual que CxC cuando no trae Área de Negocio).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Presentes {
    pub companias: bool,
    pub sucursal: bool,
    pub tipo_de_venta: bool,
}

impl Presentes {
    pub const TODAS: Presentes = Presentes { companias: true, sucursal: true, tipo_de_venta: true };

    /// Las dimensiones que trae el cubo, con el nombre que le da cada cliente (ver `artus::slug_en_cubo`).
    pub fn del_cubo(dimensiones: &[String]) -> Presentes {
        let faltan = crate::artus::dimensiones_que_faltan(&DIMENSIONES, dimensiones);
        let esta = |canonica: &str| !faltan.iter().any(|f| f == canonica);
        Presentes { companias: esta(DIMENSIONES[0]), sucursal: esta(DIMENSIONES[1]), tipo_de_venta: esta(DIMENSIONES[2]) }
    }

    /// `false` si el cubo no trae ninguna: no hay nada que calificar.
    pub fn alguna(&self) -> bool {
        self.companias || self.sucursal || self.tipo_de_venta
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
        if !self.tipo_de_venta {
            faltan.push("Tipo de venta");
        }
        faltan
    }
}

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Examen de 10 puntos por DMS, sin las filas de Tipo de venta Intercambio. 2.1: Compañía y Sucursal llenas con sus subatributos (2.5 cada una; vacío, NULL o NA la pierde). 2.2: Tipo de venta solo Flotilla o Menudeo (5 × valores válidos / valores distintos; vacío y NA cuentan como valores). Si todo cumple vale 10; con un solo punto mal o faltante vale 5 automáticamente (no hay puntos intermedios). Si el cubo no trae alguna de esas dimensiones, esa parte no se califica. El cubo promedia sus DMS.";

/// Una fila de la lectura: el servidor y los valores de cada dimensión (`None` si vino nulo).
#[derive(Debug, Clone)]
pub struct Fila {
    pub servidor: String,
    pub companias: Option<String>,
    pub sucursal: Option<String>,
    pub tipo_de_venta: Option<String>,
}

/// Una pregunta del examen: lo que vale, lo que gana y el detalle de lo que falló.
#[derive(Debug, Clone)]
pub struct Pregunta {
    pub nombre: &'static str,
    pub valor: f64,
    pub ganado: f64,
    pub detalle: Vec<String>,
}

/// El examen de un DMS o de un servidor.
#[derive(Debug, Clone)]
pub struct Examen {
    pub calificacion: f64,
    pub filas: usize,
    pub preguntas: Vec<Pregunta>,
    pub motivo: String,
}

/// Un servidor con su examen sobre sus propias filas (solo informativo).
#[derive(Debug, Clone)]
pub struct ServidorObjetivo {
    pub servidor: String,
    pub examen: Option<Examen>,
}

/// Un DMS con su examen sobre todas sus filas y el detalle por servidor.
#[derive(Debug, Clone)]
pub struct DmsObjetivo {
    pub dms: String,
    pub examen: Option<Examen>,
    pub servidores: Vec<ServidorObjetivo>,
}

/// Resultado del criterio: el promedio de los DMS con nota (`None` si ninguno tiene nota).
#[derive(Debug, Clone)]
pub struct Veredicto {
    pub calificacion: Option<f64>,
    pub dms: Vec<DmsObjetivo>,
    pub motivo: String,
}

/// Filas del cubo «Objetivos Autos» del periodo, con servidor, Compañía, Sucursal y Tipo de venta. Devuelve también si la
/// lectura quedó completa.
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
    let mut dimensiones = vec![dimension_de_servidor];
    for (slug, presente) in DIMENSIONES.iter().zip([presentes.companias, presentes.sucursal, presentes.tipo_de_venta]) {
        if presente {
            dimensiones.push(slug);
        }
    }
    let lectura = crate::lectura::leer_completa_con_indicador(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        INDICADOR_DE_OBJETIVO_UDS,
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
            // Las columnas llegan en orden y solo las dimensiones que el cubo trae: las ausentes quedan en `None`.
            let mut posicion = 1;
            let mut siguiente = |presente: bool| {
                if !presente {
                    return None;
                }
                let valor = fila.valores.get(posicion).cloned().flatten();
                posicion += 1;
                valor
            };
            let companias = siguiente(presentes.companias);
            let sucursal = siguiente(presentes.sucursal);
            let tipo_de_venta = siguiente(presentes.tipo_de_venta);
            Fila {
                servidor: fila.valores.first().cloned().flatten().unwrap_or_else(|| SIN_SERVIDOR.to_string()),
                companias,
                sucursal,
                tipo_de_venta,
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

fn tipo_de_venta(fila: &Fila) -> Option<&str> {
    fila.tipo_de_venta.as_deref()
}

/// Lo que se muestra de un valor en el detalle: «(vacío)» si viene nulo o vacío.
pub fn mostrar(valor: Option<&str>) -> String {
    match valor.map(str::trim) {
        None => VACIO.to_string(),
        Some("") => VACIO.to_string(),
        Some(texto) => texto.to_string(),
    }
}

/// Clave de comparación de un valor de Tipo de venta: sin mayúsculas, acentos ni espacios de más. Vacío es «(vacío)».
fn clave_de(valor: Option<&str>) -> String {
    let texto = valor.map(str::trim).unwrap_or("");
    if texto.is_empty() {
        return VACIO.to_string();
    }
    texto
        .to_uppercase()
        .chars()
        .map(|c| match c {
            'Á' | 'À' | 'Ä' => 'A',
            'É' | 'È' | 'Ë' => 'E',
            'Í' | 'Ì' | 'Ï' => 'I',
            'Ó' | 'Ò' | 'Ö' => 'O',
            'Ú' | 'Ù' | 'Ü' => 'U',
            otro => otro,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn es_intercambio(valor: Option<&str>) -> bool {
    clave_de(valor) == clave_de(Some(TIPO_EXCLUIDO))
}

/// Califica el examen sobre estas filas. `None` si no queda ninguna después de excluir «Intercambio».
pub fn examen(filas: &[&Fila], presentes: Presentes) -> Option<Examen> {
    if !presentes.alguna() {
        return None;
    }
    // Sin la dimensión de Tipo de venta no hay filas de Intercambio que excluir.
    let consideradas: Vec<&Fila> = filas.iter().copied().filter(|fila| !es_intercambio(tipo_de_venta(fila))).collect();
    if consideradas.is_empty() {
        return None;
    }

    // 2.1: Compañía y Sucursal, cada una vale la mitad y se pierde si alguna fila falla.
    let mitad = PUNTOS_2_1 / 2.0;
    let mut preguntas_2_1 = Vec::new();
    for (nombre, valor_de, presente) in [
        ("Compañía", companias as fn(&Fila) -> Option<&str>, presentes.companias),
        ("Sucursal", sucursal as fn(&Fila) -> Option<&str>, presentes.sucursal),
    ] {
        if !presente {
            continue;
        }
        let malas: Vec<String> = consideradas
            .iter()
            .filter(|fila| incumple(Regla::Llena, valor_de(fila)))
            .map(|fila| mostrar(valor_de(fila)))
            .collect();
        let mut detalle = Vec::new();
        let ganado = if malas.is_empty() {
            mitad
        } else {
            let distintos: BTreeSet<&str> = malas.iter().map(String::as_str).collect();
            detalle.push(format!(
                "{nombre}: {} de {} filas no cumplen ({})",
                malas.len(),
                consideradas.len(),
                distintos.into_iter().collect::<Vec<_>>().join(", ")
            ));
            0.0
        };
        preguntas_2_1.push(Pregunta { nombre, valor: mitad, ganado, detalle });
    }
    let ganado_2_1: f64 = preguntas_2_1.iter().map(|p| p.ganado).sum();
    let disponible_2_1 = mitad * preguntas_2_1.len() as f64;

    // 2.2: Tipo de venta, valores válidos sobre valores distintos (solo si el cubo la trae).
    let pregunta_2_2 = if presentes.tipo_de_venta {
        let distintos: BTreeSet<String> = consideradas.iter().map(|fila| clave_de(tipo_de_venta(fila))).collect();
        let permitidos: BTreeSet<String> = VALORES_PERMITIDOS.iter().map(|valor| clave_de(Some(valor))).collect();
        let validos: BTreeSet<&String> = distintos.iter().filter(|clave| permitidos.contains(*clave)).collect();
        let no_validos: Vec<&String> = distintos.iter().filter(|clave| !permitidos.contains(*clave)).collect();
        let ganado_2_2 = PUNTOS_2_2 * validos.len() as f64 / distintos.len() as f64;
        let mut detalle_2_2 = Vec::new();
        if !no_validos.is_empty() {
            detalle_2_2.push(format!(
                "Tipo de venta: {} de {} valores no son válidos ({})",
                no_validos.len(),
                distintos.len(),
                no_validos.iter().map(|v| v.as_str()).collect::<Vec<_>>().join(", ")
            ));
        }
        Some((
            Pregunta { nombre: "Tipo de venta", valor: PUNTOS_2_2, ganado: ganado_2_2, detalle: detalle_2_2 },
            format!(
                "2.2 Tipo de venta: {} de {} valores válidos; gana {:.2} de {PUNTOS_2_2:.0}.",
                validos.len(),
                distintos.len(),
                Nota(ganado_2_2)
            ),
        ))
    } else {
        None
    };

    // Lo que el cubo no trae no se califica: se suman solo los puntos de lo que sí hay y el examen se reescala a 10.
    let disponible = disponible_2_1 + if pregunta_2_2.is_some() { PUNTOS_2_2 } else { 0.0 };
    let ganado = ganado_2_1 + pregunta_2_2.as_ref().map(|(p, _)| p.ganado).unwrap_or(0.0);
    let total = ganado * (PUNTOS_2_1 + PUNTOS_2_2) / disponible;
    // Un solo punto mal o faltante deja el examen en 5; con todos los puntos es 10.
    let perfecto = preguntas_2_1.iter().chain(pregunta_2_2.iter().map(|(p, _)| p)).all(|p| (p.valor - p.ganado).abs() < 1e-9);
    let calificacion = if perfecto { 10.0 } else { 5.0 };

    let nombres_2_1: Vec<&str> = preguntas_2_1.iter().map(|p| p.nombre).collect();
    let de_2_1 = if (disponible_2_1 - PUNTOS_2_1).abs() < 1e-9 { format!("{PUNTOS_2_1:.0}") } else { format!("{disponible_2_1:.1}") };
    let mut partes = Vec::new();
    if !nombres_2_1.is_empty() {
        partes.push(format!("2.1 {}: gana {:.1} de {de_2_1}.", nombres_2_1.join(" y "), Nota(ganado_2_1)));
    }
    if let Some((_, texto)) = &pregunta_2_2 {
        partes.push(texto.clone());
    }
    let ausentes = presentes.faltantes();
    if !ausentes.is_empty() {
        partes.push(format!(
            "El cubo no trae {}: no se califica{} y el examen se reescala a 10.",
            ausentes.join(", "),
            if ausentes.len() == 1 { "" } else { "n" }
        ));
    }
    let detalle: Vec<String> = preguntas_2_1
        .iter()
        .chain(pregunta_2_2.iter().map(|(p, _)| p))
        .flat_map(|p| p.detalle.clone())
        .collect();
    if !detalle.is_empty() {
        partes.push(format!("Falla en: {}.", detalle.join("; ")));
    }
    if !perfecto {
        partes.push("Con un punto mal o faltante la calificación es 5.".to_string());
    }
    partes.push(format!("Total {:.2}, calificación {:.0}.", Nota(total), Nota(calificacion)));

    let mut preguntas = preguntas_2_1;
    preguntas.extend(pregunta_2_2.map(|(p, _)| p));
    Some(Examen {
        calificacion,
        filas: consideradas.len(),
        preguntas,
        motivo: partes.join(" "),
    })
}

/// El DMS de un servidor, comparando nombres sin mayúsculas, acentos ni signos.
pub fn dms_de_servidor(dms_de: &BTreeMap<String, String>, servidor: &str) -> String {
    let buscado = normalizar(servidor);
    dms_de
        .iter()
        .find(|(nombre, _)| normalizar(nombre) == buscado)
        .map(|(_, dms)| dms.clone())
        .unwrap_or_else(|| SIN_DMS.to_string())
}

/// Califica la homologación de Objetivos Autos por DMS y cubo. `dms_de` lleva servidor → DMS.
pub fn homologacion(filas: &[Fila], dms_de: &BTreeMap<String, String>) -> Veredicto {
    homologacion_con(filas, dms_de, Presentes::TODAS)
}

/// Lo mismo que [`homologacion`] para un cubo que no trae todas las dimensiones: lo que falta no se califica.
pub fn homologacion_con(filas: &[Fila], dms_de: &BTreeMap<String, String>, presentes: Presentes) -> Veredicto {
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
                .map(|(servidor, del_servidor)| ServidorObjetivo {
                    servidor: servidor.to_string(),
                    examen: examen(&del_servidor, presentes),
                })
                .collect();
            DmsObjetivo { dms: nombre, examen: examen(&del_dms, presentes), servidores }
        })
        .collect();

    let calificaciones: Vec<f64> = dms.iter().filter_map(|d| d.examen.as_ref().map(|e| e.calificacion)).collect();
    if calificaciones.is_empty() {
        return Veredicto {
            calificacion: None,
            dms,
            motivo: "Sin filas de Objetivos Autos que evaluar (todas son Intercambio o no hay periodo).".to_string(),
        };
    }
    let calificacion = promedio(&calificaciones);
    let motivo = format!(
        "Promedio de {} DMS con nota; cada DMS se califica con su examen sobre todas sus filas.",
        calificaciones.len()
    );
    Veredicto { calificacion: Some(calificacion), dms, motivo }
}

/// Promedio redondeado a dos decimales.
pub fn promedio(valores: &[f64]) -> f64 {
    let suma: f64 = valores.iter().sum();
    ((suma / valores.len() as f64) * 100.0).round() / 100.0
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn fila(servidor: &str, companias: Option<&str>, sucursal: Option<&str>, tipo: Option<&str>) -> Fila {
        Fila {
            servidor: servidor.to_string(),
            companias: companias.map(str::to_string),
            sucursal: sucursal.map(str::to_string),
            tipo_de_venta: tipo.map(str::to_string),
        }
    }

    fn dms() -> BTreeMap<String, String> {
        BTreeMap::from([("A".to_string(), "BPRO".to_string()), ("B".to_string(), "BPRO".to_string())])
    }

    #[test]
    fn todo_bien_vale_diez() {
        let filas = vec![fila("A", Some("Plasencia SA"), Some("Matriz"), Some("Flotilla")), fila("A", Some("Plasencia SA"), Some("Matriz"), Some("Menudeo"))];
        let veredicto = homologacion(&filas, &dms());
        assert_eq!(veredicto.calificacion, Some(10.0));
        assert_eq!(veredicto.dms[0].examen.as_ref().map(|e| e.calificacion), Some(10.0));
    }

    #[test]
    fn una_compania_vacia_pierde_su_mitad_y_el_examen_vale_cinco() {
        // Compañía vacía: un punto mal => 5 automático (el detalle suma 7.5).
        let filas = vec![fila("A", None, Some("Matriz"), Some("Flotilla"))];
        let examen = homologacion(&filas, &dms()).dms[0].examen.clone().expect("examen");
        assert_eq!(examen.calificacion, 5.0);
        assert!(examen.motivo.contains("Compañía: 1 de 1 filas no cumplen"), "{}", examen.motivo);
    }

    #[test]
    fn tipo_con_un_valor_no_valido_gana_la_parte_proporcional() {
        // Flotilla y Usados: 1 de 2 valores válidos => 2.5. Con un punto mal la calificación es 5.
        let filas = vec![fila("A", Some("X"), Some("Y"), Some("Flotilla")), fila("A", Some("X"), Some("Y"), Some("Usados"))];
        let examen = homologacion(&filas, &dms()).dms[0].examen.clone().expect("examen");
        assert_eq!(examen.preguntas[1].ganado, 2.5);
        assert_eq!(examen.calificacion, 5.0);
        assert!(examen.motivo.contains("Tipo de venta: 1 de 2 valores no son válidos (USADOS)"), "{}", examen.motivo);
    }

    #[test]
    fn el_na_en_tipo_cuenta_como_valor_distinto() {
        // Flotilla y NA: 1 de 2 válidos => 2.5 de 5. Total 7.5 => 8.
        let filas = vec![fila("A", Some("X"), Some("Y"), Some("Flotilla")), fila("A", Some("X"), Some("Y"), Some("NA"))];
        let examen = homologacion(&filas, &dms()).dms[0].examen.clone().expect("examen");
        assert_eq!(examen.preguntas[1].ganado, 2.5);
    }

    #[test]
    fn el_intercambio_no_se_revisa_ni_cuenta() {
        // La fila de Intercambio tiene compañía vacía y tipo raro: no cuenta; el examen queda en 10.
        let filas = vec![
            fila("A", Some("X"), Some("Y"), Some("Flotilla")),
            fila("A", None, None, Some("Intercambio")),
        ];
        let examen = homologacion(&filas, &dms()).dms[0].examen.clone().expect("examen");
        assert_eq!(examen.calificacion, 10.0);
        assert_eq!(examen.filas, 1);
    }

    #[test]
    fn un_dms_solo_con_intercambio_no_tiene_nota() {
        let filas = vec![fila("A", None, None, Some("Intercambio"))];
        let veredicto = homologacion(&filas, &dms());
        assert!(veredicto.dms[0].examen.is_none());
        assert_eq!(veredicto.calificacion, None);
    }

    #[test]
    fn el_cubo_promedia_sus_dms() {
        let dms = BTreeMap::from([("A".to_string(), "BPRO".to_string()), ("B".to_string(), "TXT".to_string())]);
        let filas = vec![
            fila("A", Some("X"), Some("Y"), Some("Flotilla")),
            fila("B", None, Some("Y"), Some("Flotilla")),
        ];
        // BPRO: 10. TXT: 5 (compañía vacía). Cubo: 7.5.
        let veredicto = homologacion(&filas, &dms);
        assert_eq!(veredicto.calificacion, Some(7.5));
    }

    #[test]
    fn sin_la_dimension_de_tipo_de_venta_se_ignora_y_se_reescala_a_diez() {
        // Cubo sin Tipo de venta: Compañía y Sucursal bien => 5 de 5 => 10 de 10.
        let presentes = Presentes { companias: true, sucursal: true, tipo_de_venta: false };
        let filas = vec![fila("A", Some("X"), Some("Y"), None)];
        let examen = homologacion_con(&filas, &dms(), presentes).dms[0].examen.clone().expect("examen");
        assert_eq!(examen.calificacion, 10.0);
        assert_eq!(examen.preguntas.len(), 2);
        assert!(examen.motivo.contains("El cubo no trae Tipo de venta"), "{}", examen.motivo);
    }

    #[test]
    fn sin_tipo_de_venta_una_sucursal_vacia_pierde_la_mitad_reescalada() {
        // Compañía bien (2.5) y Sucursal vacía (0) de 5 disponibles => 5 de 10.
        let presentes = Presentes { companias: true, sucursal: true, tipo_de_venta: false };
        let filas = vec![fila("A", Some("X"), None, None)];
        let examen = homologacion_con(&filas, &dms(), presentes).dms[0].examen.clone().expect("examen");
        assert_eq!(examen.calificacion, 5.0);
    }

    #[test]
    fn sin_ninguna_dimension_no_hay_nota() {
        let presentes = Presentes { companias: false, sucursal: false, tipo_de_venta: false };
        let filas = vec![fila("A", None, None, None)];
        assert_eq!(homologacion_con(&filas, &dms(), presentes).calificacion, None);
    }
}
