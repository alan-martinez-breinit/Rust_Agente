//! Criterio de homologación del cubo «Venta Autos».
//!
//! Por cada servidor (Company), las dimensiones siguientes no deben tener NA:
//! Compañía, Sucursal, Tipo de vehículo, Versión, Tipo de venta y, como
//! sub-atributo de sucursal, Marca sucursal. Cada dimensión es un ítem: cumple si
//! ninguna fila del servidor en el periodo tiene NA en ella.
//!
//! Calificación proporcional en tres niveles, igual que información actualizada:
//! - Servidor: 10 × ítems que cumplen / ítems.
//! - DMS: promedio de sus servidores.
//! - Cubo: promedio de sus DMS.
//!
//! La regla es pura: recibe las filas ya leídas (ver [`datos`]).

pub mod datos;

use std::collections::BTreeMap;

use serde::Serialize;

/// Calificación máxima del criterio.
pub const CALIFICACION_MAXIMA: f64 = 10.0;

/// Dimensiones del criterio: (slug en Artus, nombre para mostrar).
pub const DIMENSIONES: [(&str, &str); 6] = [
    ("companias", "Compañía"),
    ("sucursal", "Sucursal"),
    ("tipo-de-vehiculo", "Tipo de vehículo"),
    ("version", "Versión"),
    ("tipo-de-venta", "Tipo de venta"),
    ("marca-sucursal", "Marca sucursal"),
];

const SIN_SERVIDOR: &str = "(sin servidor)";
const SIN_DMS: &str = "(sin DMS)";

/// Resultado de un ítem (una dimensión de un servidor).
#[derive(Debug, Clone, Serialize)]
pub struct ItemDeHomologacion {
    pub dimension: String,
    pub filas_con_na: usize,
    pub cumple: bool,
}

/// Un servidor con sus ítems.
#[derive(Debug, Clone, Serialize)]
pub struct ServidorHomologacion {
    pub servidor: String,
    pub calificacion: f64,
    pub items: Vec<ItemDeHomologacion>,
}

/// Un DMS: promedio de sus servidores.
#[derive(Debug, Clone, Serialize)]
pub struct DmsHomologacion {
    pub dms: String,
    pub calificacion: f64,
    pub servidores: Vec<ServidorHomologacion>,
}

/// Resultado del criterio para un cliente: promedio de sus DMS.
#[derive(Debug, Clone)]
pub struct Veredicto {
    pub calificacion: f64,
    pub filas_evaluadas: usize,
    pub dms: Vec<DmsHomologacion>,
    pub motivo: String,
}

/// Califica homologación por servidor, DMS y cubo.
///
/// Cada fila trae primero el servidor y luego un valor por cada dimensión de
/// [`DIMENSIONES`], en ese orden; `None` es vacío o nulo. `dms_de` lleva
/// servidor → nombre del DMS.
pub fn homologacion(filas: &[Vec<Option<String>>], dms_de: &BTreeMap<String, String>) -> Veredicto {
    if filas.is_empty() {
        return Veredicto {
            calificacion: 0.0,
            filas_evaluadas: 0,
            dms: Vec::new(),
            motivo: "Sin filas de Venta Autos en el periodo.".to_string(),
        };
    }

    let mut por_servidor: BTreeMap<String, Vec<&Vec<Option<String>>>> = BTreeMap::new();
    for fila in filas {
        let servidor = fila
            .first()
            .cloned()
            .flatten()
            .unwrap_or_else(|| SIN_SERVIDOR.to_string());
        por_servidor.entry(servidor).or_default().push(fila);
    }

    let mut por_dms: BTreeMap<String, Vec<ServidorHomologacion>> = BTreeMap::new();
    for (servidor, filas_del_servidor) in por_servidor {
        let items: Vec<ItemDeHomologacion> = DIMENSIONES
            .iter()
            .enumerate()
            .map(|(posicion, (_, nombre))| {
                let filas_con_na = filas_del_servidor
                    .iter()
                    .filter(|fila| es_na(fila.get(posicion + 1).and_then(|valor| valor.as_deref())))
                    .count();
                ItemDeHomologacion {
                    dimension: nombre.to_string(),
                    filas_con_na,
                    cumple: filas_con_na == 0,
                }
            })
            .collect();

        let cumplen = items.iter().filter(|item| item.cumple).count();
        let calificacion = redondear_a_dos(CALIFICACION_MAXIMA * cumplen as f64 / items.len() as f64);
        let dms = dms_de.get(&servidor).cloned().unwrap_or_else(|| SIN_DMS.to_string());

        por_dms
            .entry(dms)
            .or_default()
            .push(ServidorHomologacion {
                servidor,
                calificacion,
                items,
            });
    }

    let dms: Vec<DmsHomologacion> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let calificaciones: Vec<f64> = servidores.iter().map(|s| s.calificacion).collect();
            DmsHomologacion {
                dms: nombre,
                calificacion: promedio(&calificaciones),
                servidores,
            }
        })
        .collect();

    let calificaciones_de_dms: Vec<f64> = dms.iter().map(|d| d.calificacion).collect();
    let calificacion = promedio(&calificaciones_de_dms);

    let total: usize = dms.iter().map(|d| d.servidores.len()).sum();
    let con_na: Vec<&str> = dms
        .iter()
        .flat_map(|d| d.servidores.iter())
        .filter(|s| s.calificacion < CALIFICACION_MAXIMA)
        .map(|s| s.servidor.as_str())
        .collect();
    let motivo = if con_na.is_empty() {
        format!("Los {total} servidores cumplen las {} dimensiones.", DIMENSIONES.len())
    } else {
        format!(
            "{} de {total} servidores tienen NA en alguna dimensión: {}.",
            con_na.len(),
            con_na.join(", ")
        )
    };

    Veredicto {
        calificacion,
        filas_evaluadas: filas.len(),
        dms,
        motivo,
    }
}

/// Vacío, nulo o un texto que Artus usa para decir «no aplica».
fn es_na(valor: Option<&str>) -> bool {
    match valor {
        None => true,
        Some(texto) => matches!(texto.trim().to_uppercase().as_str(), "NA" | "N/A" | "NULL"),
    }
}

/// Promedio redondeado a dos decimales. Lista vacía = 0.
fn promedio(valores: &[f64]) -> f64 {
    if valores.is_empty() {
        return 0.0;
    }
    let suma: f64 = valores.iter().sum();
    redondear_a_dos(suma / valores.len() as f64)
}

fn redondear_a_dos(valor: f64) -> f64 {
    (valor * 100.0).round() / 100.0
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const COMPLETA: [Option<&str>; 6] = [
        Some("BMW"),
        Some("BMW Interlomas"),
        Some("Sedan"),
        Some("320i"),
        Some("Menudeo"),
        Some("BMW"),
    ];

    fn fila(servidor: &str, valores: [Option<&str>; 6]) -> Vec<Option<String>> {
        let mut resultado = vec![Some(servidor.to_string())];
        resultado.extend(valores.iter().map(|v| v.map(str::to_string)));
        resultado
    }

    fn dms(pares: &[(&str, &str)]) -> BTreeMap<String, String> {
        pares
            .iter()
            .map(|(servidor, dms)| (servidor.to_string(), dms.to_string()))
            .collect()
    }

    #[test]
    fn servidores_completos_valen_diez() {
        let filas = vec![fila("A", COMPLETA), fila("B", COMPLETA)];
        let veredicto = homologacion(&filas, &dms(&[("A", "X"), ("B", "X")]));
        assert_eq!(veredicto.calificacion, 10.0);
        assert_eq!(veredicto.dms.len(), 1);
    }

    #[test]
    fn un_item_con_na_en_un_servidor_baja_solo_ese_servidor() {
        // Servidor A: tipo de venta con NA => 5 de 6 => 8.33.
        let mut con_na = COMPLETA;
        con_na[4] = Some("NA");
        let filas = vec![fila("A", con_na), fila("B", COMPLETA)];
        let veredicto = homologacion(&filas, &dms(&[("A", "X"), ("B", "X")]));
        let servidores = &veredicto.dms[0].servidores;
        let a = servidores.iter().find(|s| s.servidor == "A").expect("servidor A");
        let b = servidores.iter().find(|s| s.servidor == "B").expect("servidor B");
        assert_eq!(a.calificacion, 8.33);
        assert_eq!(b.calificacion, 10.0);
    }

    #[test]
    fn el_dms_es_el_promedio_de_sus_servidores() {
        // Servidor A completo (10) y servidor B sin ningún ítem (0) en el mismo DMS => 5.
        let filas = vec![fila("A", COMPLETA), fila("B", [Some("NA"); 6])];
        let veredicto = homologacion(&filas, &dms(&[("A", "X"), ("B", "X")]));
        assert_eq!(veredicto.dms[0].calificacion, 5.0);
        assert_eq!(veredicto.calificacion, 5.0);
    }

    #[test]
    fn el_cubo_es_el_promedio_de_sus_dms() {
        // DMS X: servidor A completo => 10. DMS Y: servidor B todo NA => 0. Cubo = 5.
        let filas = vec![fila("A", COMPLETA), fila("B", [Some("NA"); 6])];
        let veredicto = homologacion(&filas, &dms(&[("A", "X"), ("B", "Y")]));
        assert_eq!(veredicto.dms.len(), 2);
        assert_eq!(veredicto.calificacion, 5.0);
    }

    #[test]
    fn nulo_vacio_y_na_en_minusculas_cuentan_como_na() {
        let mut con_nulo = COMPLETA;
        con_nulo[3] = None;
        let mut con_minusculas = COMPLETA;
        con_minusculas[5] = Some("n/a");
        let filas = vec![fila("A", con_nulo), fila("B", con_minusculas)];
        let veredicto = homologacion(&filas, &dms(&[("A", "X"), ("B", "X")]));
        // Cada servidor pierde un ítem: 8.33 y 8.33 => DMS 8.33.
        assert_eq!(veredicto.dms[0].calificacion, 8.33);
    }

    #[test]
    fn servidor_sin_dms_queda_marcado() {
        let filas = vec![fila("A", COMPLETA)];
        let veredicto = homologacion(&filas, &BTreeMap::new());
        assert_eq!(veredicto.dms[0].dms, SIN_DMS);
    }

    #[test]
    fn sin_filas_vale_cero() {
        let veredicto = homologacion(&[], &BTreeMap::new());
        assert_eq!(veredicto.calificacion, 0.0);
        assert!(veredicto.dms.is_empty());
    }
}
