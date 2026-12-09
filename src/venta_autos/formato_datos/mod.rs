//! Criterio de formato de datos del cubo «Venta Autos».
//!
//! - Los campos cuyo nombre en Artus contiene «FECHA» deben traer una fecha
//!   válida en formato AAAA-MM-DD, o el valor por defecto `1900-01-01`.
//! - Los demás campos no deben traer nulos, vacíos ni `*NA`; su valor por defecto
//!   es `NA`.
//!
//! Cada campo es un ítem por servidor: cumple si ninguna fila del servidor en el
//! periodo lo incumple. Calificación proporcional: servidor = 10 × campos que
//! cumplen / campos evaluados; DMS = promedio de sus servidores; cubo = promedio
//! de sus DMS.
//!
//! La regla es pura: recibe las observaciones ya leídas (ver [`datos`]).

pub mod datos;

use std::collections::BTreeMap;

use chrono::NaiveDate;
use serde::Serialize;

/// Calificación máxima del criterio.
pub const CALIFICACION_MAXIMA: f64 = 10.0;
/// Valor por defecto de una fecha sin dato.
pub const FECHA_POR_DEFECTO: &str = "1900-01-01";

const SIN_SERVIDOR: &str = "(sin servidor)";
const SIN_DMS: &str = "(sin DMS)";

/// Un campo del cubo: slug y nombre en Artus.
#[derive(Debug, Clone)]
pub struct Campo {
    pub slug: String,
    pub nombre: String,
}

/// Un valor leído: servidor, campo y valor (`None` si llega nulo).
#[derive(Debug, Clone)]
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
}

/// Un servidor: calificación proporcional por campo.
#[derive(Debug, Clone, Serialize)]
pub struct ServidorFormato {
    pub servidor: String,
    pub calificacion: f64,
    pub campos: Vec<CampoFormato>,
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
    if observaciones.is_empty() {
        return Veredicto {
            calificacion: 0.0,
            dms: Vec::new(),
            motivo: "Sin datos de Venta Autos en el periodo.".to_string(),
        };
    }

    // Por servidor y campo: valores incumplidos y ejemplo del primero.
    let mut por_servidor: BTreeMap<String, BTreeMap<String, (Campo, usize, Option<String>, bool)>> = BTreeMap::new();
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
            .or_insert_with(|| (observacion.campo.clone(), 0, None, false));
        if let Some(incumplido) = incumple(&observacion.campo, observacion.valor.as_deref()) {
            entrada.1 += 1;
            if entrada.2.is_none() {
                entrada.2 = Some(incumplido);
            }
        }
    }

    let mut por_dms: BTreeMap<String, Vec<ServidorFormato>> = BTreeMap::new();
    for (servidor, campos) in por_servidor {
        let mut lista: Vec<CampoFormato> = Vec::new();
        for (slug, (campo, incumplidos, ejemplo, _)) in campos {
            lista.push(CampoFormato {
                campo: slug,
                nombre: campo.nombre.clone(),
                tipo: tipo_de(&campo).to_string(),
                valores_incumplidos: incumplidos,
                ejemplo_incumplido: ejemplo,
                cumple: incumplidos == 0,
            });
        }
        let cumplen = lista.iter().filter(|c| c.cumple).count();
        let calificacion = redondear_a_dos(CALIFICACION_MAXIMA * cumplen as f64 / lista.len() as f64);
        let dms = dms_de.get(&servidor).cloned().unwrap_or_else(|| SIN_DMS.to_string());
        por_dms.entry(dms).or_default().push(ServidorFormato {
            servidor,
            calificacion,
            campos: lista,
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
    let con_fallas: Vec<&str> = dms
        .iter()
        .flat_map(|d| d.servidores.iter())
        .filter(|s| s.calificacion < CALIFICACION_MAXIMA)
        .map(|s| s.servidor.as_str())
        .collect();
    let motivo = if con_fallas.is_empty() {
        format!("Los {total} servidores cumplen el formato de sus campos.")
    } else {
        format!(
            "{} de {total} servidores tienen campos con formato incumplido: {}.",
            con_fallas.len(),
            con_fallas.join(", ")
        )
    };

    Veredicto {
        calificacion,
        dms,
        motivo,
    }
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
    let Some(texto) = valor else {
        return Some("(nulo)".to_string());
    };
    let limpio = texto.trim();
    if es_campo_de_fecha(campo) {
        if limpio == FECHA_POR_DEFECTO || es_fecha_iso(limpio) {
            None
        } else {
            Some(limpio.to_string())
        }
    } else if limpio.is_empty() || limpio == "*NA" {
        Some(if limpio.is_empty() { "(vacío)".to_string() } else { limpio.to_string() })
    } else {
        None
    }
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
    fn en_un_campo_que_no_es_fecha_el_na_si_cumple() {
        assert_eq!(incumple(&campo("Marca"), Some("NA")), None);
        assert_eq!(incumple(&campo("Marca"), Some("BMW")), None);
    }

    #[test]
    fn nulo_vacio_y_asterisco_na_no_cumplen_en_campos_que_no_son_fecha() {
        assert!(incumple(&campo("Marca"), None).is_some());
        assert!(incumple(&campo("Marca"), Some("")).is_some());
        assert!(incumple(&campo("Marca"), Some("*NA")).is_some());
    }

    #[test]
    fn la_calificacion_del_servidor_es_proporcional_por_campo() {
        // Dos campos: uno cumple, otro no => 5.
        let observaciones = vec![obs("A", "Marca", Some("BMW")), obs("A", "Fecha Venta", Some("NA"))];
        let veredicto = formato_de_datos(&observaciones, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 5.0);
    }

    #[test]
    fn el_dms_y_el_cubo_promedian() {
        // DMS X: servidor A cumple (10). DMS Y: servidor B no cumple (0). Cubo = 5.
        let observaciones = vec![
            obs("A", "Marca", Some("BMW")),
            obs("B", "Marca", Some("*NA")),
        ];
        let veredicto = formato_de_datos(&observaciones, &dms(&[("A", "X"), ("B", "Y")]));
        assert_eq!(veredicto.dms.len(), 2);
        assert_eq!(veredicto.calificacion, 5.0);
    }

    #[test]
    fn sin_observaciones_vale_cero() {
        let veredicto = formato_de_datos(&[], &BTreeMap::new());
        assert_eq!(veredicto.calificacion, 0.0);
    }
}
