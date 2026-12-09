//! Criterio de nulos, NA o vacíos del cubo «Venta Autos».
//!
//! Por cada servidor, las dimensiones siguientes no deben tener NULL, NA ni
//! vacíos: Compañía, Sucursal, Cliente, Tipo de vehículo, Versión, Nuevo/usado,
//! Marca sucursal y Tipo de venta. En Nuevo/usado, además, solo se permiten los
//! valores «AUTOS NUEVOS» y «AUTOS USADOS». Cada dimensión es un ítem: cumple si
//! ninguna fila del servidor en el periodo falla en ella.
//!
//! Calificación proporcional en tres niveles, igual que homologación:
//! - Servidor: 10 × ítems que cumplen / ítems.
//! - DMS: promedio de sus servidores.
//! - Cubo: promedio de sus DMS.
//!
//! La regla es pura: recibe las filas ya leídas con la misma lectura que
//! homologación (ver `venta_autos::homologacion::datos`).

use std::collections::BTreeMap;

use serde::Serialize;

use crate::venta_autos::homologacion::ItemDeHomologacion;

/// Calificación máxima del criterio.
pub const CALIFICACION_MAXIMA: f64 = 10.0;

/// Dimensiones del criterio: (slug en Artus, nombre para mostrar).
pub const DIMENSIONES: [(&str, &str); 8] = [
    ("companias", "Compañía"),
    ("sucursal", "Sucursal"),
    ("clientes", "Cliente"),
    ("tipo-de-vehiculo", "Tipo de vehículo"),
    ("version", "Versión"),
    ("nuevousado", "Nuevo/usado"),
    ("marca-sucursal", "Marca sucursal"),
    ("tipo-de-venta", "Tipo de venta"),
];

/// Valores permitidos en Nuevo/usado.
pub const VALORES_NUEVO_USADO: [&str; 2] = ["AUTOS NUEVOS", "AUTOS USADOS"];

const SIN_SERVIDOR: &str = "(sin servidor)";
const SIN_DMS: &str = "(sin DMS)";

/// Un servidor con sus ítems.
#[derive(Debug, Clone, Serialize)]
pub struct ServidorNulls {
    pub servidor: String,
    pub calificacion: f64,
    pub items: Vec<ItemDeHomologacion>,
}

/// Un DMS: promedio de sus servidores.
#[derive(Debug, Clone, Serialize)]
pub struct DmsNulls {
    pub dms: String,
    pub calificacion: f64,
    pub servidores: Vec<ServidorNulls>,
}

/// Resultado del criterio para un cliente: promedio de sus DMS.
#[derive(Debug, Clone)]
pub struct Veredicto {
    pub calificacion: f64,
    pub dms: Vec<DmsNulls>,
    pub motivo: String,
}

/// Califica nulos, NA o vacíos por servidor, DMS y cubo.
///
/// Cada fila trae primero el servidor y luego un valor por cada dimensión de
/// [`DIMENSIONES`], en ese mismo orden; `None` es vacío o nulo.
pub fn nulls_na_vacios(filas: &[Vec<Option<String>>], dms_de: &BTreeMap<String, String>) -> Veredicto {
    if filas.is_empty() {
        return Veredicto {
            calificacion: 0.0,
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

    let mut por_dms: BTreeMap<String, Vec<ServidorNulls>> = BTreeMap::new();
    for (servidor, filas_del_servidor) in por_servidor {
        let items: Vec<ItemDeHomologacion> = DIMENSIONES
            .iter()
            .enumerate()
            .map(|(posicion, (_, nombre))| {
                let filas_con_falla = filas_del_servidor
                    .iter()
                    .filter(|fila| falla(posicion, fila.get(posicion + 1).and_then(|valor| valor.as_deref())))
                    .count();
                ItemDeHomologacion {
                    dimension: nombre.to_string(),
                    filas_con_na: filas_con_falla,
                    cumple: filas_con_falla == 0,
                }
            })
            .collect();

        let cumplen = items.iter().filter(|item| item.cumple).count();
        let calificacion = redondear_a_dos(CALIFICACION_MAXIMA * cumplen as f64 / items.len() as f64);
        let dms = dms_de.get(&servidor).cloned().unwrap_or_else(|| SIN_DMS.to_string());

        por_dms.entry(dms).or_default().push(ServidorNulls {
            servidor,
            calificacion,
            items,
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
    let con_falla: Vec<&str> = dms
        .iter()
        .flat_map(|d| d.servidores.iter())
        .filter(|s| s.calificacion < CALIFICACION_MAXIMA)
        .map(|s| s.servidor.as_str())
        .collect();
    let motivo = if con_falla.is_empty() {
        format!("Los {total} servidores no tienen nulos, NA ni vacíos en las {} dimensiones.", DIMENSIONES.len())
    } else {
        format!(
            "{} de {total} servidores tienen nulos, NA, vacíos o valores no permitidos: {}.",
            con_falla.len(),
            con_falla.join(", ")
        )
    };

    Veredicto {
        calificacion,
        dms,
        motivo,
    }
}

/// Falla si el valor está vacío, es nulo o un texto «no aplica». En Nuevo/usado,
/// además, falla cualquier valor fuera de [`VALORES_NUEVO_USADO`].
fn falla(posicion: usize, valor: Option<&str>) -> bool {
    let Some(texto) = valor else {
        return true;
    };
    let limpio = texto.trim().to_uppercase();
    if limpio.is_empty() || matches!(limpio.as_str(), "NA" | "N/A" | "NULL") {
        return true;
    }
    if DIMENSIONES[posicion].0 == "nuevousado" {
        return !VALORES_NUEVO_USADO.contains(&limpio.as_str());
    }
    false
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

    const COMPLETA: [Option<&str>; 8] = [
        Some("BMW"),
        Some("BMW Interlomas"),
        Some("Cliente Uno"),
        Some("Sedan"),
        Some("320i"),
        Some("AUTOS NUEVOS"),
        Some("BMW"),
        Some("Menudeo"),
    ];

    fn fila(servidor: &str, valores: [Option<&str>; 8]) -> Vec<Option<String>> {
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
    fn sin_fallas_vale_diez() {
        let filas = vec![fila("A", COMPLETA)];
        let veredicto = nulls_na_vacios(&filas, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 10.0);
    }

    #[test]
    fn un_nulo_baja_la_calificacion_del_servidor() {
        // 7 de 8 ítems cumplen => 8.75.
        let mut con_nulo = COMPLETA;
        con_nulo[2] = None;
        let filas = vec![fila("A", con_nulo)];
        let veredicto = nulls_na_vacios(&filas, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 8.75);
    }

    #[test]
    fn na_y_vacio_y_null_fallan() {
        let mut con_na = COMPLETA;
        con_na[0] = Some("NA");
        let mut con_vacio = COMPLETA;
        con_vacio[1] = Some("   ");
        let mut con_null = COMPLETA;
        con_null[7] = Some("null");
        let filas = vec![fila("A", con_na), fila("A", con_vacio), fila("A", con_null)];
        let veredicto = nulls_na_vacios(&filas, &dms(&[("A", "X")]));
        // Tres ítems fallan (uno por fila) => 5 de 8 => 6.25.
        assert_eq!(veredicto.calificacion, 6.25);
    }

    #[test]
    fn nuevo_usado_solo_acepta_los_dos_valores() {
        let mut otro = COMPLETA;
        otro[5] = Some("SEMINUEVOS");
        let filas = vec![fila("A", otro)];
        let veredicto = nulls_na_vacios(&filas, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 8.75);
    }

    #[test]
    fn nuevo_usado_acepta_usados_en_minusculas() {
        let mut usados = COMPLETA;
        usados[5] = Some("autos usados");
        let filas = vec![fila("A", usados)];
        let veredicto = nulls_na_vacios(&filas, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 10.0);
    }

    #[test]
    fn el_dms_y_el_cubo_promedian() {
        // DMS X: servidor A sin fallas => 10. DMS Y: servidor B con todo vacío => 0. Cubo = 5.
        let filas = vec![fila("A", COMPLETA), fila("B", [None; 8])];
        let veredicto = nulls_na_vacios(&filas, &dms(&[("A", "X"), ("B", "Y")]));
        assert_eq!(veredicto.dms.len(), 2);
        assert_eq!(veredicto.calificacion, 5.0);
    }

    #[test]
    fn sin_filas_vale_cero() {
        let veredicto = nulls_na_vacios(&[], &BTreeMap::new());
        assert_eq!(veredicto.calificacion, 0.0);
    }
}
