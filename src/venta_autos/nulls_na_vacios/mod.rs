//! Criterio de nulos, NA o vacíos del cubo «Venta Autos».
//!
//! Por cada servidor, las dimensiones siguientes no deben tener NULL, `*NA` ni
//! vacíos: Compañía, Sucursal, Cliente, Tipo de vehículo, Versión, Nuevo/usado,
//! Marca sucursal y Tipo de venta. «NULL» vale como valor nulo y también como el texto «NULL».
//! En Nuevo/usado, además, solo se permiten los valores «AUTOS NUEVOS» y «AUTOS USADOS».
//! Cada dimensión es un ítem: cumple si ninguna fila del servidor en el periodo falla en ella.
//!
//! El texto «NA» (sin asterisco) es de homologación, no de este criterio: no se penaliza dos veces.
//!
//! Cuando una dimensión falla, el detalle del servidor (`nota`) dice cuál dimensión es y qué valor se encontró.
//!
//! Calificación en tres niveles:
//! - Servidor, todo o nada: 10 si todas sus dimensiones cumplen; 5 si alguna falla.
//! - DMS: promedio de sus servidores.
//! - Cubo: promedio de sus DMS.
//!
//! La regla es pura: recibe las filas ya leídas con la misma lectura que
//! homologación (ver `venta_autos::homologacion::datos`).

use std::collections::BTreeMap;

use serde::Serialize;

use crate::venta_autos::homologacion::{
    Hallazgo, ItemDeHomologacion, VALOR_VACIO, celda, contexto_de, detalle_de_dimensiones,
    unidades_de_fila,
};

/// Calificación máxima del criterio.
pub const CALIFICACION_MAXIMA: f64 = 10.0;
/// Calificación de un servidor con al menos un problema: todo o nada, como en prefijos.
pub const CALIFICACION_CON_FALLA: f64 = 5.0;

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

/// Columnas que se leen solo para explicar dónde salió un problema (no se evalúan): (slug en Artus, nombre).
/// En cada fila van después de las dimensiones, y al final las unidades.
pub const CONTEXTO: [(&str, &str); 1] = [("vin", "VIN")];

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
    /// Por qué sacó esa calificación y en qué dimensiones está el problema.
    pub nota: String,
    /// Filas del servidor que se revisaron (las de la lectura, con unidades distintas de 0).
    pub filas_evaluadas: i64,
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
        let filas_evaluadas = filas_del_servidor.len() as i64;
        // Columnas de la fila: servidor, dimensiones, contexto (VIN) y, al final, unidades.
        let columna_vin = DIMENSIONES.len() + 1;
        let columna_unidades = columna_vin + CONTEXTO.len();
        let columna_cliente = DIMENSIONES.iter().position(|(slug, _)| *slug == "clientes").map(|p| p + 1).unwrap_or(0);
        let items: Vec<ItemDeHomologacion> = DIMENSIONES
            .iter()
            .enumerate()
            .map(|(posicion, (_, nombre))| {
                let problemas: Vec<Hallazgo> = filas_del_servidor
                    .iter()
                    .filter_map(|fila| {
                        let valor = problema(posicion, celda(fila, posicion + 1))?;
                        Some(Hallazgo {
                            valor,
                            contexto: contexto_de(
                                &[("Cliente", celda(fila, columna_cliente)), ("VIN", celda(fila, columna_vin))],
                                nombre,
                            ),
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
        let dms = dms_de.get(&servidor).cloned().unwrap_or_else(|| SIN_DMS.to_string());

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
    // Motivo corto: qué dimensión falla en cada servidor va en su detalle, no aquí.
    let con_falla = dms
        .iter()
        .flat_map(|d| d.servidores.iter())
        .filter(|s| s.items.iter().any(|item| !item.cumple))
        .count();
    let motivo = if con_falla == 0 {
        format!("Los {total} servidores no tienen nulos, *NA ni vacíos en las {} dimensiones.", DIMENSIONES.len())
    } else {
        format!("{con_falla} de {total} servidores tienen nulos, *NA, vacíos o valores no permitidos.")
    };

    Veredicto {
        calificacion,
        dms,
        motivo,
    }
}

/// «El servidor X sacó 6.25 porque tiene nulos, *NA, vacíos o valores no permitidos en: Versión (2 filas: «null»).»
fn nota_del_servidor(servidor: &str, calificacion: f64, items: &[ItemDeHomologacion]) -> String {
    let detalle = detalle_de_dimensiones(items);
    if detalle.is_empty() {
        format!("El servidor {servidor} sacó {calificacion:.2}: ninguna de sus {} dimensiones tiene nulos, *NA ni vacíos.", items.len())
    } else {
        format!("El servidor {servidor} sacó {calificacion:.2} porque tiene nulos, *NA, vacíos o valores no permitidos en: {detalle}.")
    }
}

/// El valor con el que falla la dimensión, o `None` si cumple. Falla si el valor está vacío o es nulo, si es el texto
/// «NULL» o `*NA`. En Nuevo/usado, además, falla cualquier valor fuera de [`VALORES_NUEVO_USADO`].
fn problema(posicion: usize, valor: Option<&str>) -> Option<String> {
    let Some(texto) = valor else {
        return Some(VALOR_VACIO.to_string());
    };
    let recortado = texto.trim();
    let limpio = recortado.to_uppercase();
    if limpio.is_empty() {
        return Some(VALOR_VACIO.to_string());
    }
    if matches!(limpio.as_str(), "NULL" | "*NA") {
        return Some(recortado.to_string());
    }
    if DIMENSIONES[posicion].0 == "nuevousado" && !VALORES_NUEVO_USADO.contains(&limpio.as_str()) {
        return Some(recortado.to_string());
    }
    None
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
        assert_eq!(veredicto.calificacion, 5.0);
    }

    #[test]
    fn star_na_y_vacio_y_null_fallan() {
        let mut con_star_na = COMPLETA;
        con_star_na[0] = Some("*NA");
        let mut con_vacio = COMPLETA;
        con_vacio[1] = Some("   ");
        let mut con_null = COMPLETA;
        con_null[7] = Some("null");
        let filas = vec![fila("A", con_star_na), fila("A", con_vacio), fila("A", con_null)];
        let veredicto = nulls_na_vacios(&filas, &dms(&[("A", "X")]));
        // Tres ítems fallan (uno por fila) => 5 de 8 => 6.25.
        assert_eq!(veredicto.calificacion, 5.0);
    }

    #[test]
    fn el_texto_na_sin_asterisco_es_de_homologacion_y_no_falla_aqui() {
        let mut con_na = COMPLETA;
        con_na[1] = Some("NA");
        con_na[4] = Some("N/A");
        let filas = vec![fila("A", con_na)];
        let veredicto = nulls_na_vacios(&filas, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 10.0);
    }

    #[test]
    fn star_na_en_cliente_falla_aunque_traiga_ventas() {
        // El cliente «*NA» es el cliente vacío de Artus: la dimensión Cliente falla.
        let mut sin_cliente = COMPLETA;
        sin_cliente[2] = Some("*NA");
        let filas = vec![fila("BYD Interlomas", sin_cliente)];
        let veredicto = nulls_na_vacios(&filas, &dms(&[("BYD Interlomas", "X")]));
        let byd = &veredicto.dms[0].servidores[0];
        let cliente = byd.items.iter().find(|item| item.dimension == "Cliente").expect("Cliente");
        assert!(!cliente.cumple);
        assert_eq!(cliente.valores_encontrados, vec!["*NA".to_string()]);
        assert_eq!(byd.calificacion, 5.0);
    }

    #[test]
    fn el_detalle_dice_en_que_dimension_estan_los_problemas_y_que_valor_se_encontro() {
        // Captura de BYD Interlomas: la versión llega como el texto «null» en dos filas y el cliente como «*NA».
        let mut version_null = COMPLETA;
        version_null[4] = Some("null");
        let mut version_null_y_sin_cliente = COMPLETA;
        version_null_y_sin_cliente[4] = Some("null");
        version_null_y_sin_cliente[2] = Some("*NA");
        let filas = vec![
            fila("BYD Interlomas", version_null),
            fila("BYD Interlomas", version_null_y_sin_cliente),
            fila("BMW", COMPLETA),
        ];
        let veredicto = nulls_na_vacios(&filas, &dms(&[("BYD Interlomas", "X"), ("BMW", "X")]));

        let servidores = &veredicto.dms[0].servidores;
        let byd = servidores.iter().find(|s| s.servidor == "BYD Interlomas").expect("BYD");
        assert_eq!(byd.calificacion, 5.0);
        assert!(
            byd.nota.contains("Cliente (1 fila): «*NA»") && byd.nota.contains("Versión (2 filas): «null»"),
            "nota: {}",
            byd.nota
        );
        assert_eq!(veredicto.motivo, "1 de 2 servidores tienen nulos, *NA, vacíos o valores no permitidos.");

        let bmw = servidores.iter().find(|s| s.servidor == "BMW").expect("BMW");
        assert!(bmw.nota.contains("ninguna de sus 8 dimensiones"), "nota: {}", bmw.nota);
    }

    #[test]
    fn el_detalle_dice_el_cliente_el_vin_y_las_unidades_donde_salio_el_null() {
        // KIA Tlahuac: cliente «NA», versión «null», VIN «NA», 2 unidades. Fila: servidor, 8 dimensiones, VIN y unidades.
        let mut version_null = COMPLETA;
        version_null[2] = Some("NA");
        version_null[4] = Some("null");
        let mut fila_kia = fila("KIA Tlahuac", version_null);
        fila_kia.push(Some("NA".to_string()));
        fila_kia.push(Some("2".to_string()));
        let veredicto = nulls_na_vacios(&[fila_kia], &dms(&[("KIA Tlahuac", "BPRO")]));
        let kia = &veredicto.dms[0].servidores[0];
        let version = kia.items.iter().find(|i| i.dimension == "Versión").expect("Versión");
        assert_eq!(version.ejemplos, vec!["«null» en Cliente «NA», VIN «NA» (2 unidades)".to_string()]);
        assert!(
            kia.nota.contains("Versión (1 fila): «null» en Cliente «NA», VIN «NA» (2 unidades)"),
            "nota: {}",
            kia.nota
        );
        assert_eq!(kia.calificacion, 5.0);
    }

    #[test]
    fn un_valor_vacio_se_cita_como_vacio() {
        let mut sin_sucursal = COMPLETA;
        sin_sucursal[1] = None;
        let filas = vec![fila("A", sin_sucursal)];
        let veredicto = nulls_na_vacios(&filas, &dms(&[("A", "X")]));
        let a = &veredicto.dms[0].servidores[0];
        assert!(a.nota.contains("Sucursal (1 fila): «(vacío)»"), "nota: {}", a.nota);
    }

    #[test]
    fn nuevo_usado_fuera_de_los_valores_permitidos_cita_el_valor() {
        let mut otro = COMPLETA;
        otro[5] = Some("SEMINUEVOS");
        let filas = vec![fila("A", otro)];
        let veredicto = nulls_na_vacios(&filas, &dms(&[("A", "X")]));
        let a = &veredicto.dms[0].servidores[0];
        assert!(a.nota.contains("Nuevo/usado (1 fila): «SEMINUEVOS»"), "nota: {}", a.nota);
    }

    #[test]
    fn nuevo_usado_solo_acepta_los_dos_valores() {
        let mut otro = COMPLETA;
        otro[5] = Some("SEMINUEVOS");
        let filas = vec![fila("A", otro)];
        let veredicto = nulls_na_vacios(&filas, &dms(&[("A", "X")]));
        assert_eq!(veredicto.calificacion, 5.0);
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
        assert_eq!(veredicto.calificacion, 7.5);
    }

    #[test]
    fn sin_filas_vale_cero() {
        let veredicto = nulls_na_vacios(&[], &BTreeMap::new());
        assert_eq!(veredicto.calificacion, 0.0);
    }
}
