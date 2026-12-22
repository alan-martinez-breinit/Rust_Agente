//! Criterio de homologación del cubo «CxC» (skill `CxC/2-homologacion` y la global `Global/2-homologacion`).
//!
//! Examen de 10 puntos **por DMS** (cada DMS es una evaluación aparte y el cubo promedia sus DMS), con dos preguntas de 5
//! puntos. Este cubo no trae Tipo de venta, así que no se excluye ninguna fila:
//! - **2.1 Compañía y Sucursal llenas con sus subatributos** (2.5 cada una): gana su mitad si ninguna fila tiene vacío,
//!   nulo, «NULL» o «NA»; si alguna falla, la pierde.
//! - **2.2 Área de Negocio solo con Autos Nuevos, Autos Seminuevos, Servicio, HyP y Refacciones**: gana
//!   5 × (valores válidos / valores distintos). Vacío y «NA» cuentan como un valor más y cualquier otro valor es error.
//!   Se compara sin mayúsculas, acentos, espacios ni signos.
//!
//! Hay clientes cuyo cubo no trae Área de Negocio (Plasencia II, por ejemplo): esa pregunta no se puede calificar, así que
//! el examen se hace solo con 2.1 y se reescala a 10 (la nota del servidor lo dice).
//!
//! La calificación del DMS es la suma redondeada al entero más cercano (la mitad sube). El examen de cada servidor usa sus
//! propias filas y es solo informativo. Reutiliza los tipos de `objetivo_autos::homologacion`, así que el JSON sale igual.

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use reqwest::Client;

use crate::backend::normalizar;
use crate::salida::Nota;
use crate::inventario_autos::homologacion::{Regla, incumple};
pub use crate::objetivo_autos::homologacion::{DmsObjetivo, Examen, Pregunta, ServidorObjetivo, Veredicto};
use crate::objetivo_autos::homologacion::{dms_de_servidor, mostrar, promedio};
pub use crate::objetivo_servicios::homologacion::Presentes;

const SIN_SERVIDOR: &str = "(sin servidor)";
const VACIO: &str = "(vacío)";
/// Puntos de la pregunta 2.1 (Compañía y Sucursal) y de la 2.2 (Área de Negocio).
pub const PUNTOS_2_1: f64 = 5.0;
pub const PUNTOS_2_2: f64 = 5.0;
/// Los únicos valores de Área de Negocio que cuentan como válidos.
pub const VALORES_PERMITIDOS: [&str; 5] = ["Autos Nuevos", "Autos Seminuevos", "Servicio", "HyP", "Refacciones"];

/// Dimensiones que el cubo debe traer: Compañía y Sucursal. El servidor va antes, en la lectura.
pub const DIMENSIONES: [&str; 2] = ["companias", "sucursal"];
/// Dimensión de Área de Negocio (algunos clientes no la traen).
pub const DIMENSION_DE_AREA: &str = "area-de-negocio";

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Examen de 10 puntos por DMS. 2.1: Compañía y Sucursal llenas con sus subatributos (2.5 cada una; vacío, NULL o NA la pierde). 2.2: Área de Negocio solo Autos Nuevos, Autos Seminuevos, Servicio, HyP y Refacciones (5 × valores válidos / valores distintos; vacío y NA cuentan como valores). Si el cubo no trae Área de Negocio, el examen se hace solo con 2.1 y se reescala a 10. Si todo cumple vale 10; con un solo punto mal o faltante vale 5 automáticamente (no hay puntos intermedios); el cubo promedia sus DMS.";

/// Una fila de la lectura: el servidor y los valores de cada dimensión (`None` si vino nulo).
#[derive(Debug, Clone)]
pub struct Fila {
    pub servidor: String,
    pub companias: Option<String>,
    pub sucursal: Option<String>,
    /// Vacío siempre si el cubo no trae Área de Negocio.
    pub area_de_negocio: Option<String>,
}

/// Filas del cubo del periodo, con servidor, Compañía, Sucursal y, si `con_area`, Área de Negocio. Devuelve también si la
/// lectura quedó completa.
#[allow(clippy::too_many_arguments)]
pub async fn filas(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    indicador: &str,
    dimension_de_servidor: &str,
    presentes: Presentes,
    con_area: bool,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<Fila>, bool), String> {
    let mut dimensiones = vec![dimension_de_servidor];
    dimensiones.extend(presentes.a_leer());
    if con_area {
        dimensiones.push(DIMENSION_DE_AREA);
    }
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
            // El Área de Negocio va después de las dimensiones presentes.
            let posicion_del_area = 1 + presentes.a_leer().len();
            Fila {
                servidor: fila.valores.first().cloned().flatten().unwrap_or_else(|| SIN_SERVIDOR.to_string()),
                companias,
                sucursal,
                area_de_negocio: if con_area { fila.valores.get(posicion_del_area).cloned().flatten() } else { None },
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

/// Clave de comparación de un valor de Área de Negocio: sin mayúsculas, acentos, espacios ni signos. Vacío es «(vacío)».
fn clave_de(valor: Option<&str>) -> String {
    let texto = valor.map(str::trim).unwrap_or("");
    if texto.is_empty() { VACIO.to_string() } else { normalizar(texto) }
}

/// Califica el examen sobre estas filas. `None` si no hay ninguna.
pub fn examen(filas: &[&Fila], presentes: Presentes, con_area: bool) -> Option<Examen> {
    if filas.is_empty() || !(presentes.alguna() || con_area) {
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
        let malas: Vec<String> = filas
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
                filas.len(),
                distintos.into_iter().collect::<Vec<_>>().join(", ")
            ));
            0.0
        };
        preguntas_2_1.push(Pregunta { nombre, valor: mitad, ganado, detalle });
    }
    let ganado_2_1: f64 = preguntas_2_1.iter().map(|p| p.ganado).sum();

    let disponible_2_1 = mitad * preguntas_2_1.len() as f64;
    let mut partes = Vec::new();
    if !preguntas_2_1.is_empty() {
        let nombres: Vec<&str> = preguntas_2_1.iter().map(|p| p.nombre).collect();
        let de = if (disponible_2_1 - PUNTOS_2_1).abs() < 1e-9 { format!("{PUNTOS_2_1:.0}") } else { format!("{disponible_2_1:.1}") };
        partes.push(format!("2.1 {}: gana {:.1} de {de}.", nombres.join(" y "), Nota(ganado_2_1)));
    }
    let ausentes = presentes.faltantes();
    if !ausentes.is_empty() {
        partes.push(format!("El cubo no trae {}: no se califica y el examen se reescala a 10.", ausentes.join(", ")));
    }
    let mut preguntas = preguntas_2_1;
    let total = if con_area {
        // 2.2: Área de Negocio, valores válidos sobre valores distintos.
        let mut distintos: BTreeMap<String, String> = BTreeMap::new();
        for fila in filas {
            distintos
                .entry(clave_de(fila.area_de_negocio.as_deref()))
                .or_insert_with(|| mostrar(fila.area_de_negocio.as_deref()));
        }
        let permitidos: BTreeSet<String> = VALORES_PERMITIDOS.iter().map(|valor| clave_de(Some(valor))).collect();
        let validos = distintos.keys().filter(|clave| permitidos.contains(*clave)).count();
        let no_validos: Vec<&String> =
            distintos.iter().filter(|(clave, _)| !permitidos.contains(*clave)).map(|(_, texto)| texto).collect();
        let ganado_2_2 = PUNTOS_2_2 * validos as f64 / distintos.len() as f64;
        let mut detalle = Vec::new();
        if !no_validos.is_empty() {
            detalle.push(format!(
                "Área de Negocio: {} de {} valores no son válidos ({})",
                no_validos.len(),
                distintos.len(),
                no_validos.iter().map(|v| v.as_str()).collect::<Vec<_>>().join(", ")
            ));
        }
        partes.push(format!(
            "2.2 Área de Negocio: {validos} de {} valores válidos; gana {:.2} de {PUNTOS_2_2:.0}.",
            distintos.len(),
            Nota(ganado_2_2)
        ));
        preguntas.push(Pregunta { nombre: "Área de Negocio", valor: PUNTOS_2_2, ganado: ganado_2_2, detalle });
        (ganado_2_1 + ganado_2_2) * (PUNTOS_2_1 + PUNTOS_2_2) / (disponible_2_1 + PUNTOS_2_2)
    } else {
        partes.push("2.2 Área de Negocio: el cubo no la trae; no se califica y el examen se reescala a 10.".to_string());
        ganado_2_1 * (PUNTOS_2_1 + PUNTOS_2_2) / disponible_2_1
    };
    // Un solo punto mal o faltante deja el examen en 5; con todos los puntos es 10.
    let perfecto = preguntas.iter().all(|p| (p.valor - p.ganado).abs() < 1e-9);
    let calificacion = if perfecto { 10.0 } else { 5.0 };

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

/// Califica la homologación de CxC por DMS y cubo. `dms_de` lleva servidor → DMS.
pub fn homologacion(filas: &[Fila], dms_de: &BTreeMap<String, String>, presentes: Presentes, con_area: bool) -> Veredicto {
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
                    examen: examen(&del_servidor, presentes, con_area),
                })
                .collect();
            DmsObjetivo { dms: nombre, examen: examen(&del_dms, presentes, con_area), servidores }
        })
        .collect();

    let calificaciones: Vec<f64> = dms.iter().filter_map(|d| d.examen.as_ref().map(|e| e.calificacion)).collect();
    if calificaciones.is_empty() {
        return Veredicto {
            calificacion: None,
            dms,
            motivo: "Sin filas de CxC que evaluar (no hay datos en el periodo).".to_string(),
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

    fn fila(servidor: &str, companias: Option<&str>, sucursal: Option<&str>, area: Option<&str>) -> Fila {
        Fila {
            servidor: servidor.to_string(),
            companias: companias.map(str::to_string),
            sucursal: sucursal.map(str::to_string),
            area_de_negocio: area.map(str::to_string),
        }
    }

    fn dms() -> BTreeMap<String, String> {
        BTreeMap::from([("A".to_string(), "BPRO".to_string()), ("B".to_string(), "TXT".to_string())])
    }

    #[test]
    fn todo_bien_vale_diez() {
        let filas = vec![
            fila("A", Some("Plasencia SA"), Some("Matriz"), Some("Autos Nuevos")),
            fila("A", Some("Plasencia SA"), Some("Matriz"), Some("HyP")),
            fila("A", Some("Plasencia SA"), Some("Matriz"), Some("Autos Seminuevos")),
        ];
        let veredicto = homologacion(&filas, &dms(), Presentes::TODAS, true);
        assert_eq!(veredicto.calificacion, Some(10.0));
    }

    #[test]
    fn el_area_se_compara_sin_acentos_ni_mayusculas() {
        let filas = vec![fila("A", Some("X"), Some("Y"), Some("AUTOS SEMINUEVOS")), fila("A", Some("X"), Some("Y"), Some("refacciones"))];
        assert_eq!(homologacion(&filas, &dms(), Presentes::TODAS, true).calificacion, Some(10.0));
    }

    #[test]
    fn un_area_no_valida_gana_la_parte_proporcional() {
        // Servicio y Usados: 1 de 2 válidos => 2.5 de detalle; con un punto mal la calificación es 5.
        let filas = vec![fila("A", Some("X"), Some("Y"), Some("Servicio")), fila("A", Some("X"), Some("Y"), Some("Usados"))];
        let examen = homologacion(&filas, &dms(), Presentes::TODAS, true).dms[0].examen.clone().expect("examen");
        assert_eq!(examen.preguntas[2].ganado, 2.5);
        assert_eq!(examen.calificacion, 5.0);
        assert!(examen.motivo.contains("Área de Negocio: 1 de 2 valores no son válidos (Usados)"), "{}", examen.motivo);
    }

    #[test]
    fn el_na_y_el_vacio_cuentan_como_valores_distintos() {
        // Servicio, NA y vacío: 1 de 3 válidos.
        let filas = vec![
            fila("A", Some("X"), Some("Y"), Some("Servicio")),
            fila("A", Some("X"), Some("Y"), Some("NA")),
            fila("A", Some("X"), Some("Y"), None),
        ];
        let examen = homologacion(&filas, &dms(), Presentes::TODAS, true).dms[0].examen.clone().expect("examen");
        assert!((examen.preguntas[2].ganado - 5.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn una_compania_vacia_pierde_su_mitad() {
        // Compañía vacía: un punto mal => 5 automático (el detalle suma 7.5).
        let filas = vec![fila("A", None, Some("Matriz"), Some("Servicio"))];
        let examen = homologacion(&filas, &dms(), Presentes::TODAS, true).dms[0].examen.clone().expect("examen");
        assert_eq!(examen.calificacion, 5.0);
        assert!(examen.motivo.contains("Compañía: 1 de 1 filas no cumplen"), "{}", examen.motivo);
    }

    #[test]
    fn sin_area_en_el_cubo_el_examen_se_reescala_a_diez() {
        let bien = vec![fila("A", Some("X"), Some("Y"), None)];
        assert_eq!(homologacion(&bien, &dms(), Presentes::TODAS, false).calificacion, Some(10.0));
        // Solo Sucursal bien: 2.5 de 5 => 5 de 10.
        let mal = vec![fila("A", None, Some("Y"), None)];
        let examen = homologacion(&mal, &dms(), Presentes::TODAS, false).dms[0].examen.clone().expect("examen");
        assert_eq!(examen.calificacion, 5.0);
        assert!(examen.motivo.contains("el cubo no la trae"), "{}", examen.motivo);
    }

    #[test]
    fn el_cubo_promedia_sus_dms() {
        let filas = vec![
            fila("A", Some("X"), Some("Y"), Some("Servicio")),
            fila("B", None, Some("Y"), Some("Servicio")),
        ];
        // BPRO: 10. TXT: 5 (un punto mal). Cubo: 7.5.
        assert_eq!(homologacion(&filas, &dms(), Presentes::TODAS, true).calificacion, Some(7.5));
    }

    #[test]
    fn sin_filas_no_hay_nota() {
        let veredicto = homologacion(&[], &dms(), Presentes::TODAS, true);
        assert_eq!(veredicto.calificacion, None);
    }

    #[test]
    fn sin_sucursal_ni_area_la_compania_vale_diez() {
        let presentes = Presentes { companias: true, sucursal: false };
        let filas = vec![fila("A", Some("X"), None, None)];
        assert_eq!(homologacion(&filas, &dms(), presentes, false).calificacion, Some(10.0));
    }

    #[test]
    fn sin_sucursal_pero_con_area_se_reescala_con_lo_que_hay() {
        // Compañía bien (2.5) + Área bien (5) de 7.5 disponibles => 10.
        let presentes = Presentes { companias: true, sucursal: false };
        let filas = vec![fila("A", Some("X"), None, Some("Servicio"))];
        assert_eq!(homologacion(&filas, &dms(), presentes, true).calificacion, Some(10.0));
    }
}
