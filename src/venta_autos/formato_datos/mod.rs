//! Criterio de formato de datos del cubo «Venta Autos».
//!
//! - Solo se revisan los campos cuyo nombre en Artus contiene «FECHA»: deben traer
//!   una fecha válida en formato AAAA-MM-DD, o el valor por defecto `1900-01-01`.
//!   Los demás campos no se revisan.
//!
//! Cada campo de fecha es un ítem por servidor: cumple si ninguna fila del servidor
//! en el periodo lo incumple. Calificación todo o nada por servidor: 10 si todos sus
//! campos de fecha cumplen; 5 si alguno falla. DMS = promedio de sus servidores;
//! cubo = promedio de sus DMS.
//!
//! La regla es pura: recibe las observaciones ya leídas (ver [`datos`]).

pub mod datos;

use std::collections::BTreeMap;

use chrono::NaiveDate;
use serde::Serialize;

/// Calificación máxima del criterio.
pub const CALIFICACION_MAXIMA: f64 = 10.0;
/// Calificación de un servidor con al menos un problema: todo o nada.
pub const CALIFICACION_CON_FALLA: f64 = 5.0;
/// Valor por defecto de una fecha sin dato.
pub const FECHA_POR_DEFECTO: &str = "1900-01-01";

const SIN_SERVIDOR: &str = "(sin servidor)";
const SIN_DMS: &str = "(sin DMS)";

/// Un campo del cubo: slug y nombre en Artus.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Campo {
    pub slug: String,
    pub nombre: String,
}

/// Un valor leído: servidor, campo y valor (`None` si llega nulo).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Observacion {
    pub servidor: String,
    pub campo: Campo,
    pub valor: Option<String>,
}

/// Un campo evaluado en un servidor.
#[derive(Debug, Clone, Serialize)]
pub struct CampoFormato {
    pub campo: String,
    pub nombre: String,
    pub tipo: String,
    pub valores_incumplidos: usize,
    pub ejemplo_incumplido: Option<String>,
    pub cumple: bool,
    /// Filas del servidor que se revisaron para este campo. `null` si no se pudo medir.
    pub filas_evaluadas: Option<i64>,
}

/// Un servidor: calificación proporcional por campo.
#[derive(Debug, Clone, Serialize)]
pub struct ServidorFormato {
    pub servidor: String,
    pub calificacion: f64,
    pub campos: Vec<CampoFormato>,
    /// Filas del servidor que se revisaron (las de cualquiera de sus campos).
    pub filas_evaluadas: i64,
    /// Qué campos incumplen y con qué valor: ««*NA» en C.P (1 fila), Categoria (2 filas)».
    pub nota: String,
}

/// Un DMS: promedio de sus servidores.
#[derive(Debug, Clone, Serialize)]
pub struct DmsFormato {
    pub dms: String,
    pub calificacion: f64,
    pub servidores: Vec<ServidorFormato>,
}

/// Resultado del criterio para un cliente.
#[derive(Debug, Clone)]
pub struct Veredicto {
    pub calificacion: f64,
    pub dms: Vec<DmsFormato>,
    pub motivo: String,
}

/// Califica formato de datos por servidor, DMS y cubo.
pub fn formato_de_datos(observaciones: &[Observacion], dms_de: &BTreeMap<String, String>) -> Veredicto {
    formato_de_datos_con(observaciones, dms_de, "Venta Autos", &|_| false)
}

/// Igual que [`formato_de_datos`] para otro cubo, con campos **obligatorios** (`es_obligatorio`): además de la regla de
/// fecha, deben venir llenos (ni nulo, ni vacío, ni «NA», «*NA» o «NULL»). `cubo` es el nombre que va en el motivo.
pub fn formato_de_datos_con(
    observaciones: &[Observacion],
    dms_de: &BTreeMap<String, String>,
    cubo: &str,
    es_obligatorio: &dyn Fn(&Campo) -> bool,
) -> Veredicto {
    if observaciones.is_empty() {
        return Veredicto {
            calificacion: 0.0,
            dms: Vec::new(),
            motivo: format!("Sin datos de {cubo} en el periodo."),
        };
    }

    // Por servidor y campo: valores incumplidos y ejemplo del primero.
    let mut por_servidor: BTreeMap<String, BTreeMap<String, (Campo, usize, Option<String>, usize)>> = BTreeMap::new();
    for observacion in observaciones {
        let servidor = if observacion.servidor.is_empty() {
            SIN_SERVIDOR.to_string()
        } else {
            observacion.servidor.clone()
        };
        let entrada = por_servidor
            .entry(servidor)
            .or_default()
            .entry(observacion.campo.slug.clone())
            .or_insert_with(|| (observacion.campo.clone(), 0, None, 0));
        entrada.3 += 1;
        let obligatorio = es_obligatorio(&observacion.campo);
        if let Some(incumplido) = incumple_con(&observacion.campo, observacion.valor.as_deref(), obligatorio) {
            entrada.1 += 1;
            if entrada.2.is_none() {
                entrada.2 = Some(incumplido);
            }
        }
    }

    let mut por_dms: BTreeMap<String, Vec<ServidorFormato>> = BTreeMap::new();
    for (servidor, campos) in por_servidor {
        let mut lista: Vec<CampoFormato> = Vec::new();
        for (slug, (campo, incumplidos, ejemplo, filas)) in campos {
            lista.push(CampoFormato {
                campo: slug,
                nombre: campo.nombre.clone(),
                tipo: tipo_de(&campo).to_string(),
                valores_incumplidos: incumplidos,
                ejemplo_incumplido: ejemplo,
                cumple: incumplidos == 0,
                filas_evaluadas: Some(filas as i64),
            });
        }
        let cumplen = lista.iter().filter(|c| c.cumple).count();
        let calificacion = if cumplen == lista.len() { CALIFICACION_MAXIMA } else { CALIFICACION_CON_FALLA };
        let filas_evaluadas = lista.iter().filter_map(|c| c.filas_evaluadas).max().unwrap_or(0);
        let nota = nota_del_servidor(&servidor, calificacion, &lista);
        let dms = dms_de.get(&servidor).cloned().unwrap_or_else(|| SIN_DMS.to_string());
        por_dms.entry(dms).or_default().push(ServidorFormato {
            servidor,
            calificacion,
            campos: lista,
            filas_evaluadas,
            nota,
        });
    }

    let dms: Vec<DmsFormato> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let califs: Vec<f64> = servidores.iter().map(|s| s.calificacion).collect();
            DmsFormato {
                dms: nombre,
                calificacion: promedio(&califs),
                servidores,
            }
        })
        .collect();

    let califs_dms: Vec<f64> = dms.iter().map(|d| d.calificacion).collect();
    let calificacion = promedio(&califs_dms);
    let total: usize = dms.iter().map(|d| d.servidores.len()).sum();
    let con_fallas = dms
        .iter()
        .flat_map(|d| d.servidores.iter())
        .filter(|s| s.calificacion < CALIFICACION_MAXIMA)
        .count();
    // Motivo corto: qué campos fallan en cada servidor va en su nota.
    let motivo = if con_fallas == 0 {
        format!("Los {total} servidores cumplen el formato de sus campos.")
    } else {
        format!("{con_fallas} de {total} servidores tienen campos con formato incumplido.")
    };

    Veredicto {
        calificacion,
        dms,
        motivo,
    }
}

/// Nota del servidor: los campos que incumplen, agrupados por el valor que traen.
/// «El servidor X sacó 5.00 porque tiene formato incumplido en 3 campos: «*NA» en C.P (1 fila), Categoria (2 filas).»
fn nota_del_servidor(servidor: &str, calificacion: f64, campos: &[CampoFormato]) -> String {
    let fallan: Vec<&CampoFormato> = campos.iter().filter(|c| !c.cumple).collect();
    if fallan.is_empty() {
        return format!("El servidor {servidor} sacó {calificacion:.2}: sus {} campos cumplen el formato.", campos.len());
    }
    let mut por_valor: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for campo in &fallan {
        let valor = campo.ejemplo_incumplido.clone().unwrap_or_else(|| "(sin valor)".to_string());
        let filas = if campo.valores_incumplidos == 1 { "fila" } else { "filas" };
        por_valor.entry(valor).or_default().push(format!("{} ({} {filas})", campo.nombre, campo.valores_incumplidos));
    }
    let detalle = por_valor
        .iter()
        .map(|(valor, nombres)| format!("«{valor}» en {}", nombres.join(", ")))
        .collect::<Vec<_>>()
        .join("; ");
    let campos_txt = if fallan.len() == 1 { "1 campo" } else { &format!("{} campos", fallan.len()) };
    format!("El servidor {servidor} sacó {calificacion:.2} porque tiene formato incumplido en {campos_txt}: {detalle}.")
}

/// `true` si el nombre del campo indica fecha («FECHA» en cualquier mayúscula).
pub fn es_campo_de_fecha(campo: &Campo) -> bool {
    campo.nombre.to_uppercase().contains("FECHA")
}

fn tipo_de(campo: &Campo) -> &'static str {
    if es_campo_de_fecha(campo) {
        "fecha"
    } else {
        "texto"
    }
}

/// Devuelve el valor incumplido, o `None` si el valor cumple la regla del campo.
pub fn incumple(campo: &Campo, valor: Option<&str>) -> Option<String> {
    incumple_con(campo, valor, false)
}

/// Igual que [`incumple`]; con `obligatorio`, el campo además debe venir lleno aunque no sea de fecha.
pub fn incumple_con(campo: &Campo, valor: Option<&str>, obligatorio: bool) -> Option<String> {
    if obligatorio {
        if let Some(sin_llenar) = valor_sin_llenar(valor) {
            return Some(sin_llenar);
        }
    }
    // Los campos que no son de fecha ni obligatorios no se revisan, tengan el valor que tengan.
    if !es_campo_de_fecha(campo) {
        return None;
    }
    let Some(texto) = valor else {
        return Some("(nulo)".to_string());
    };
    let limpio = texto.trim();
    if limpio == FECHA_POR_DEFECTO || es_fecha_iso(limpio) {
        None
    } else {
        Some(limpio.to_string())
    }
}

/// El valor con el que un campo obligatorio no está lleno: nulo, vacío, «(vacío)», «NA», «N/A», «*NA» o «NULL».
fn valor_sin_llenar(valor: Option<&str>) -> Option<String> {
    let Some(texto) = valor else {
        return Some("(nulo)".to_string());
    };
    let limpio = texto.trim();
    if limpio.is_empty() {
        return Some("(vacío)".to_string());
    }
    let mayusculas = limpio.to_uppercase();
    if limpio == "(vacío)" || matches!(mayusculas.as_str(), "NA" | "N/A" | "*NA" | "NULL") {
        return Some(limpio.to_string());
    }
    None
}

/// Fecha válida en formato AAAA-MM-DD.
pub fn es_fecha_iso(texto: &str) -> bool {
    // Artus devuelve algunas fechas con hora exacta de medianoche: se aceptan.
    let fecha = texto.strip_suffix(" 00:00:00").unwrap_or(texto);
    fecha.len() == 10 && NaiveDate::parse_from_str(fecha, "%Y-%m-%d").is_ok()
}

fn promedio(valores: &[f64]) -> f64 {
    if valores.is_empty() {
        return 0.0;
    }
    redondear_a_dos(valores.iter().sum::<f64>() / valores.len() as f64)
}

fn redondear_a_dos(valor: f64) -> f64 {
    (valor * 100.0).round() / 100.0
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn campo(nombre: &str) -> Campo {
        Campo {
            slug: nombre.to_lowercase().replace(' ', "-"),
            nombre: nombre.to_string(),
        }
    }

    fn obs(servidor: &str, nombre: &str, valor: Option<&str>) -> Observacion {
        Observacion {
            servidor: servidor.to_string(),
            campo: campo(nombre),
            valor: valor.map(str::to_string),
        }
    }

    fn dms(pares: &[(&str, &str)]) -> BTreeMap<String, String> {
        pares.iter().map(|(s, d)| (s.to_string(), d.to_string())).collect()
    }

    #[test]
    fn una_fecha_valida_cumple() {
        assert_eq!(incumple(&campo("Fecha Venta"), Some("2026-12-01")), None);
    }

    #[test]
    fn la_fecha_por_defecto_cumple() {
        assert_eq!(incumple(&campo("FechaNota"), Some("1900-01-01")), None);
    }

    #[test]
    fn una_fecha_con_otro_formato_no_cumple() {
        assert!(incumple(&campo("Fecha Venta"), Some("2026/12/01")).is_some());
        assert!(incumple(&campo("Fecha Venta"), Some("2026-13-01")).is_some());
    }

    #[test]
    fn la_fecha_con_medianoche_cumple_y_otra_hora_no() {
        assert_eq!(incumple(&campo("Fecha Venta"), Some("2026-12-01 00:00:00")), None);
        assert!(incumple(&campo("Fecha Venta"), Some("2026-12-01 10:30:00")).is_some());
    }

    #[test]
    fn na_en_un_campo_de_fecha_no_cumple() {
        assert!(incumple(&campo("Fecha Entrega"), Some("NA")).is_some());
        assert!(incumple(&campo("Fecha Entrega"), Some("*NA")).is_some());
        assert!(incumple(&campo("Fecha Entrega"), None).is_some());
    }

    #[test]
    fn un_campo_que_no_es_fecha_no_se_revisa() {
        // Ni NA, ni nulo, ni vacío, ni *NA cuentan en campos que no son de fecha.
        assert_eq!(incumple(&campo("Marca"), Some("NA")), None);
        assert_eq!(incumple(&campo("Marca"), None), None);
        assert_eq!(incumple(&campo("Marca"), Some("")), None);
        assert_eq!(incumple(&campo("Marca"), Some("*NA")), None);
    }

    #[test]
    fn un_servidor_con_todas_sus_fechas_validas_vale_diez_aunque_otros_campos_fallen() {
        let observaciones = vec![
            obs("A", "Fecha Venta", Some("2026-12-01")),
            obs("A", "Marca", Some("*NA")),
            obs("A", "Ciudad", None),
        ];
        let veredicto = formato_de_datos(&observaciones, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 10.0);
    }

    #[test]
    fn la_calificacion_del_servidor_es_todo_o_nada_por_campo_de_fecha() {
        // Dos campos de fecha: uno cumple, otro no => 5, aunque sea solo uno de dos.
        let observaciones = vec![obs("A", "Fecha Entrega", Some("2026-12-01")), obs("A", "Fecha Venta", Some("NA"))];
        let veredicto = formato_de_datos(&observaciones, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 5.0);
    }

    #[test]
    fn el_dms_y_el_cubo_promedian() {
        // DMS X: servidor A con fechas válidas (10). DMS Y: servidor B con una fecha NA (5). Cubo = 7.5.
        let observaciones = vec![
            obs("A", "Fecha Venta", Some("2026-12-01")),
            obs("B", "Fecha Venta", Some("NA")),
        ];
        let veredicto = formato_de_datos(&observaciones, &dms(&[("A", "X"), ("B", "Y")]));
        assert_eq!(veredicto.dms.len(), 2);
        assert_eq!(veredicto.calificacion, 7.5);
    }

    #[test]
    fn un_campo_obligatorio_que_no_es_fecha_debe_venir_lleno() {
        let numero = campo("Numero Refaccion");
        assert!(incumple_con(&numero, None, true).is_some());
        assert!(incumple_con(&numero, Some(""), true).is_some());
        assert!(incumple_con(&numero, Some("*NA"), true).is_some());
        assert_eq!(incumple_con(&numero, Some("A-123"), true), None);
        // Sin ser obligatorio, un campo que no es de fecha no se revisa.
        assert_eq!(incumple_con(&numero, Some("*NA"), false), None);
    }

    #[test]
    fn un_obligatorio_baja_al_servidor_y_los_demas_campos_siguen_igual() {
        let observaciones = vec![obs("A", "Fecha Venta", Some("2026-12-01")), obs("A", "Numero Refaccion", Some("NA"))];
        let solo_numero = |campo: &Campo| campo.nombre == "Numero Refaccion";
        let con = formato_de_datos_con(&observaciones, &dms(&[("A", "X")]), "Inventario Refacciones", &solo_numero);
        assert_eq!(con.calificacion, 5.0);
        let sin = formato_de_datos(&observaciones, &dms(&[("A", "X")]));
        assert_eq!(sin.calificacion, 10.0);
    }

    #[test]
    fn sin_observaciones_vale_cero() {
        let veredicto = formato_de_datos(&[], &BTreeMap::new());
        assert_eq!(veredicto.calificacion, 0.0);
    }

    #[test]
    fn la_nota_dice_los_campos_exactos_que_fallan_y_con_que_valor() {
        let observaciones = vec![
            obs("A", "Fecha Venta", Some("NA")),
            obs("A", "Fecha Entrega", Some("NA")),
            obs("A", "Fecha Entrega", Some("NA")),
            obs("A", "Marca", Some("*NA")),
        ];
        let veredicto = formato_de_datos(&observaciones, &BTreeMap::new());
        let a = &veredicto.dms[0].servidores[0];
        assert_eq!(a.calificacion, 5.0);
        assert!(
            a.nota.contains("formato incumplido en 2 campos: «NA» en Fecha Entrega (2 filas), Fecha Venta (1 fila)"),
            "nota: {}",
            a.nota
        );
        assert_eq!(veredicto.motivo, "1 de 1 servidores tienen campos con formato incumplido.");
    }
}
