//! Criterio de nulos, NA o vacíos del cubo «Inventario Autos».
//!
//! Por cada servidor (Company), estas dimensiones no deben tener NULL, `*NA` ni vacíos: Compañía, Sucursal, Tipo de
//! vehículo, Versión, Nuevo/usado y Marca sucursal. El texto «NA» (sin asterisco) es de homologación, no de este
//! criterio. Solo se evalúan las filas con existencia distinta de 0.
//!
//! Calificación todo o nada por servidor: 10 si todas sus dimensiones cumplen; 5 si alguna falla. El DMS promedia a sus
//! servidores y el cubo a sus DMS. Reutiliza los tipos y el criterio de salida de Venta Autos
//! (`crate::venta_autos::nulls_na_vacios`) y la lectura de `inventario_autos::homologacion::filas`.

use std::collections::BTreeMap;

use crate::backend::normalizar;
use crate::venta_autos::homologacion::{
    Hallazgo, ItemDeHomologacion, VALOR_VACIO, celda, detalle_de_dimensiones, unidades_de_fila,
};
use crate::venta_autos::nulls_na_vacios::{
    CALIFICACION_CON_FALLA, CALIFICACION_MAXIMA, DmsNulls, ServidorNulls, Veredicto,
};

const SIN_SERVIDOR: &str = "(sin servidor)";
const SIN_DMS: &str = "(sin DMS)";

/// Dimensiones del criterio: (slug en Artus, nombre para mostrar). «nuevousado» también lee «nuevo-usado».
pub const DIMENSIONES: [(&str, &str); 6] = [
    ("companias", "Compañía"),
    ("sucursal", "Sucursal"),
    ("tipo-de-vehiculo", "Tipo de vehículo"),
    ("version", "Versión"),
    ("nuevousado", "Nuevo/usado"),
    ("marca-sucursal", "Marca sucursal"),
];

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Compañía, Sucursal, Tipo de vehículo, Versión, Nuevo/usado y Marca sucursal no deben tener NULL, *NA ni vacíos. Solo se evalúan las filas con existencia distinta de 0. El servidor vale 10 si todo cumple y 5 si algo falla.";

/// El valor con el que falla la dimensión, o `None` si cumple. Falla si el valor es nulo o vacío, o si es el texto
/// «NULL» o `*NA`. El «NA» sin asterisco no es de este criterio.
fn problema(valor: Option<&str>) -> Option<String> {
    let Some(texto) = valor else {
        return Some(VALOR_VACIO.to_string());
    };
    let recortado = texto.trim();
    let limpio = recortado.to_uppercase();
    if limpio.is_empty() || recortado == VALOR_VACIO {
        return Some(VALOR_VACIO.to_string());
    }
    if matches!(limpio.as_str(), "NULL" | "*NA") {
        return Some(recortado.to_string());
    }
    None
}

/// Califica nulos, NA o vacíos de Inventario Autos por servidor, DMS y cubo. Cada fila trae primero el servidor, luego un
/// valor por cada dimensión de [`DIMENSIONES`] y al final la existencia. `dms_de` lleva servidor → DMS.
pub fn nulos(filas: &[Vec<Option<String>>], dms_de: &BTreeMap<String, String>) -> Veredicto {
    if filas.is_empty() {
        return Veredicto {
            calificacion: 0.0,
            dms: Vec::new(),
            motivo: "Sin filas de Inventario Autos con existencia en el periodo.".to_string(),
        };
    }

    let mut por_servidor: BTreeMap<String, Vec<&Vec<Option<String>>>> = BTreeMap::new();
    for fila in filas {
        let servidor = fila.first().cloned().flatten().unwrap_or_else(|| SIN_SERVIDOR.to_string());
        por_servidor.entry(servidor).or_default().push(fila);
    }

    // Columnas: servidor, una por dimensión, y al final la existencia.
    let columna_unidades = DIMENSIONES.len() + 1;
    let mut por_dms: BTreeMap<String, Vec<ServidorNulls>> = BTreeMap::new();
    for (servidor, filas_del_servidor) in por_servidor {
        let filas_evaluadas = filas_del_servidor.len() as i64;
        let items: Vec<ItemDeHomologacion> = DIMENSIONES
            .iter()
            .enumerate()
            .map(|(posicion, (_, nombre))| {
                let problemas: Vec<Hallazgo> = filas_del_servidor
                    .iter()
                    .filter_map(|fila| {
                        let valor = problema(celda(fila, posicion + 1))?;
                        Some(Hallazgo {
                            valor,
                            contexto: String::new(),
                            unidades: unidades_de_fila(fila, columna_unidades),
                        })
                    })
                    .collect();
                ItemDeHomologacion::desde_problemas(nombre, &problemas, filas_evaluadas)
            })
            .collect();

        let cumplen = items.iter().filter(|item| item.cumple).count();
        let calificacion = if cumplen == items.len() { CALIFICACION_MAXIMA } else { CALIFICACION_CON_FALLA };
        let nota = nota_del_servidor(&servidor, calificacion, &items);
        let dms = dms_de_servidor(dms_de, &servidor);
        por_dms.entry(dms).or_default().push(ServidorNulls {
            servidor,
            calificacion,
            items,
            nota,
            filas_evaluadas,
        });
    }

    let dms: Vec<DmsNulls> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let calificaciones: Vec<f64> = servidores.iter().map(|s| s.calificacion).collect();
            DmsNulls {
                dms: nombre,
                calificacion: promedio(&calificaciones),
                servidores,
            }
        })
        .collect();

    let calificaciones_de_dms: Vec<f64> = dms.iter().map(|d| d.calificacion).collect();
    let calificacion = promedio(&calificaciones_de_dms);
    let total: usize = dms.iter().map(|d| d.servidores.len()).sum();
    let con_falla = dms
        .iter()
        .flat_map(|d| d.servidores.iter())
        .filter(|s| s.items.iter().any(|item| !item.cumple))
        .count();
    let motivo = if con_falla == 0 {
        format!("Los {total} servidores no tienen nulos, *NA ni vacíos en las {} dimensiones.", DIMENSIONES.len())
    } else {
        format!("{con_falla} de {total} servidores tienen nulos, *NA o vacíos.")
    };

    Veredicto {
        calificacion,
        dms,
        motivo,
    }
}

/// DMS de un servidor, comparando nombres sin mayúsculas, acentos ni signos.
fn dms_de_servidor(dms_de: &BTreeMap<String, String>, servidor: &str) -> String {
    let buscado = normalizar(servidor);
    dms_de
        .iter()
        .find(|(nombre, _)| normalizar(nombre) == buscado)
        .map(|(_, dms)| dms.clone())
        .unwrap_or_else(|| SIN_DMS.to_string())
}

/// Nota del servidor: qué dimensión falla, con qué valor y en cuántas filas.
fn nota_del_servidor(servidor: &str, calificacion: f64, items: &[ItemDeHomologacion]) -> String {
    let detalle = detalle_de_dimensiones(items);
    if detalle.is_empty() {
        format!(
            "El servidor {servidor} sacó {calificacion:.2}: ninguna de sus {} dimensiones tiene nulos, *NA ni vacíos.",
            items.len()
        )
    } else {
        format!("El servidor {servidor} sacó {calificacion:.2} porque tiene nulos, *NA o vacíos en: {detalle}.")
    }
}

fn promedio(valores: &[f64]) -> f64 {
    if valores.is_empty() {
        return 0.0;
    }
    ((valores.iter().sum::<f64>() / valores.len() as f64) * 100.0).round() / 100.0
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn nulo_vacio_null_y_asterisco_na_no_cumplen() {
        assert!(problema(None).is_some());
        assert!(problema(Some("")).is_some());
        assert!(problema(Some("NULL")).is_some());
        assert!(problema(Some("*NA")).is_some());
    }

    #[test]
    fn un_valor_normal_cumple_y_el_na_sin_asterisco_no_es_de_este_criterio() {
        assert!(problema(Some("Sedan")).is_none());
        assert!(problema(Some("AUTOS NUEVOS")).is_none());
        assert!(problema(Some("NA")).is_none());
    }
}
