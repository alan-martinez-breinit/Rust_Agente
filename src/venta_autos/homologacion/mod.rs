//! Criterio de homologación del cubo «Venta Autos».
//!
//! Por cada servidor (Company), las dimensiones siguientes no deben tener NA:
//! Compañía, Sucursal, Tipo de vehículo, Versión, Tipo de venta, VIN y, como
//! sub-atributo de sucursal, Marca sucursal. Cada dimensión es un ítem: cumple si
//! ninguna fila del servidor en el periodo tiene NA en ella. Un VIN «NA» es un error de homologación.
//! Solo se evalúan las filas con unidades vendidas distintas de 0, como en prefijos.
//!
//! Aquí solo cuenta el texto «NA». Un valor nulo, vacío, el texto «NULL» o `*NA` es del criterio
//! de nulos, no de este: no se penaliza dos veces el mismo dato.
//!
//! Cuando una dimensión falla, el detalle del servidor (`nota`) dice cuál dimensión es y qué valor se encontró.
//!
//! Calificación en tres niveles:
//! - Servidor, todo o nada: 10 si todas sus dimensiones cumplen; 5 si alguna tiene NA.
//! - DMS: promedio de sus servidores.
//! - Cubo: promedio de sus DMS.
//!
//! La regla es pura: recibe las filas ya leídas (ver [`datos`]).

pub mod datos;

use std::collections::BTreeMap;

use serde::Serialize;

/// Calificación máxima del criterio.
pub const CALIFICACION_MAXIMA: f64 = 10.0;
/// Calificación de un servidor con al menos un problema: todo o nada, como en prefijos.
pub const CALIFICACION_CON_FALLA: f64 = 5.0;

/// Dimensiones del criterio: (slug en Artus, nombre para mostrar).
pub const DIMENSIONES: [(&str, &str); 7] = [
    ("companias", "Compañía"),
    ("sucursal", "Sucursal"),
    ("tipo-de-vehiculo", "Tipo de vehículo"),
    ("version", "Versión"),
    ("tipo-de-venta", "Tipo de venta"),
    ("marca-sucursal", "Marca sucursal"),
    ("vin", "VIN"),
];

const SIN_SERVIDOR: &str = "(sin servidor)";
const SIN_DMS: &str = "(sin DMS)";
/// Cuántos valores distintos se citan por dimensión en el detalle.
const VALORES_CITADOS: usize = 3;
/// Cómo se cita un valor vacío o nulo.
pub const VALOR_VACIO: &str = "(vacío)";

/// Columnas que se leen solo para explicar dónde salió un problema (no se evalúan): (slug en Artus, nombre).
/// En cada fila van después de las dimensiones, y al final las unidades.
pub const CONTEXTO: [(&str, &str); 1] = [("clientes", "Cliente")];
/// Cuántos ejemplos de dónde salió el problema se citan por dimensión.
const EJEMPLOS_CITADOS: usize = 3;

/// Un valor con problema que se encontró en una fila, y dónde salió.
#[derive(Debug, Clone)]
pub struct Hallazgo {
    pub valor: String,
    /// Otros datos de la fila que la identifican: «Cliente «NA», VIN «NA»». Vacío si no se leyeron.
    pub contexto: String,
    pub unidades: Option<f64>,
}

/// La celda de una fila: `None` si no existe o está vacía.
pub fn celda(fila: &[Option<String>], posicion: usize) -> Option<&str> {
    fila.get(posicion).and_then(|valor| valor.as_deref())
}

/// Unidades de una fila (van en la última columna leída).
pub fn unidades_de_fila(fila: &[Option<String>], posicion: usize) -> Option<f64> {
    celda(fila, posicion).and_then(|texto| texto.trim().parse().ok())
}

/// «Cliente «NA», VIN «NA»»: los datos de la fila menos la dimensión que falla. Lo vacío se cita como «(vacío)».
pub fn contexto_de(datos: &[(&str, Option<&str>)], excluir: &str) -> String {
    datos
        .iter()
        .filter(|(nombre, _)| *nombre != excluir)
        .map(|(nombre, valor)| {
            let texto = valor.map(str::trim).filter(|t| !t.is_empty()).unwrap_or(VALOR_VACIO);
            format!("{nombre} «{texto}»")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn unidades_en_texto(unidades: f64) -> String {
    let entero = (unidades - unidades.round()).abs() < 1e-9;
    let numero = if entero { format!("{unidades:.0}") } else { format!("{unidades}") };
    if numero == "1" { "1 unidad".to_string() } else { format!("{numero} unidades") }
}

/// Resultado de un ítem (una dimensión de un servidor). Lo comparten homologación y nulos.
#[derive(Debug, Clone, Serialize)]
pub struct ItemDeHomologacion {
    pub dimension: String,
    /// Filas del servidor en el periodo donde esta dimensión tiene el problema.
    pub filas_con_na: usize,
    pub cumple: bool,
    /// Valores distintos que se encontraron en esas filas (los primeros), para decir qué hay en la dimensión.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub valores_encontrados: Vec<String>,
    /// Dónde salió el problema, con el valor, el cliente, el VIN y las unidades: ««null» en Cliente «NA», VIN «NA» (2 unidades)».
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ejemplos: Vec<String>,
    /// Filas del servidor que se revisaron para esta dimensión. `null` si no se pudo medir.
    pub filas_evaluadas: Option<i64>,
}

impl ItemDeHomologacion {
    /// Ítem de una dimensión a partir de los hallazgos de sus filas (uno por fila con problema).
    pub fn desde_problemas(dimension: &str, problemas: &[Hallazgo], filas_evaluadas: i64) -> Self {
        let mut distintos: Vec<String> = Vec::new();
        // Mismo valor y mismo contexto: un solo ejemplo con las unidades sumadas.
        let mut agrupados: BTreeMap<(String, String), Option<f64>> = BTreeMap::new();
        for hallazgo in problemas {
            if !distintos.contains(&hallazgo.valor) {
                distintos.push(hallazgo.valor.clone());
            }
            let suma = agrupados.entry((hallazgo.valor.clone(), hallazgo.contexto.clone())).or_insert(None);
            if let Some(unidades) = hallazgo.unidades {
                *suma = Some(suma.unwrap_or(0.0) + unidades);
            }
        }
        distintos.sort();
        distintos.truncate(VALORES_CITADOS);
        let mut ejemplos: Vec<(f64, String)> = agrupados
            .into_iter()
            .map(|((valor, contexto), unidades)| {
                let mut texto = format!("«{valor}»");
                if !contexto.is_empty() {
                    texto.push_str(&format!(" en {contexto}"));
                }
                if let Some(unidades) = unidades {
                    texto.push_str(&format!(" ({})", unidades_en_texto(unidades)));
                }
                (unidades.map(f64::abs).unwrap_or(0.0), texto)
            })
            .collect();
        ejemplos.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.1.cmp(&b.1)));
        ejemplos.truncate(EJEMPLOS_CITADOS);
        Self {
            dimension: dimension.to_string(),
            filas_con_na: problemas.len(),
            cumple: problemas.is_empty(),
            valores_encontrados: distintos,
            ejemplos: ejemplos.into_iter().map(|(_, texto)| texto).collect(),
            filas_evaluadas: Some(filas_evaluadas),
        }
    }
}

/// Las dimensiones que fallan, con cuántas filas, qué valor se encontró y dónde salió:
/// «Versión (2 filas): «null» en Cliente «NA», VIN «NA» (2 unidades)». Vacío si todo cumple.
pub fn detalle_de_dimensiones(items: &[ItemDeHomologacion]) -> String {
    items
        .iter()
        .filter(|item| !item.cumple)
        .map(|item| {
            let filas = if item.filas_con_na == 1 { "fila" } else { "filas" };
            if item.ejemplos.is_empty() {
                format!("{} ({} {filas})", item.dimension, item.filas_con_na)
            } else {
                format!("{} ({} {filas}): {}", item.dimension, item.filas_con_na, item.ejemplos.join(" / "))
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Un servidor con sus ítems.
#[derive(Debug, Clone, Serialize)]
pub struct ServidorHomologacion {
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
        let filas_evaluadas = filas_del_servidor.len() as i64;
        // Columnas de la fila: servidor, dimensiones, contexto (cliente) y, al final, unidades.
        let columna_cliente = DIMENSIONES.len() + 1;
        let columna_unidades = columna_cliente + CONTEXTO.len();
        let columna_vin = DIMENSIONES.iter().position(|(slug, _)| *slug == "vin").map(|p| p + 1).unwrap_or(0);
        let items: Vec<ItemDeHomologacion> = DIMENSIONES
            .iter()
            .enumerate()
            .map(|(posicion, (_, nombre))| {
                let problemas: Vec<Hallazgo> = filas_del_servidor
                    .iter()
                    .filter_map(|fila| {
                        let valor = celda(fila, posicion + 1);
                        es_na(valor).then(|| Hallazgo {
                            valor: valor.unwrap_or_default().trim().to_string(),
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

        por_dms
            .entry(dms)
            .or_default()
            .push(ServidorHomologacion {
                servidor,
                calificacion,
                items,
                nota,
                filas_evaluadas,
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
    // Motivo corto: qué dimensión falla en cada servidor va en su detalle, no aquí.
    let con_na = dms
        .iter()
        .flat_map(|d| d.servidores.iter())
        .filter(|s| s.items.iter().any(|item| !item.cumple))
        .count();
    let motivo = if con_na == 0 {
        format!("Los {total} servidores cumplen las {} dimensiones.", DIMENSIONES.len())
    } else {
        format!("{con_na} de {total} servidores tienen NA en alguna dimensión.")
    };

    Veredicto {
        calificacion,
        filas_evaluadas: filas.len(),
        dms,
        motivo,
    }
}

/// «El servidor X sacó 8.33 porque tiene NA en: Versión (2 filas: «NA»).»
fn nota_del_servidor(servidor: &str, calificacion: f64, items: &[ItemDeHomologacion]) -> String {
    let detalle = detalle_de_dimensiones(items);
    if detalle.is_empty() {
        format!("El servidor {servidor} sacó {calificacion:.2}: ninguna de sus {} dimensiones tiene NA.", items.len())
    } else {
        format!("El servidor {servidor} sacó {calificacion:.2} porque tiene NA en: {detalle}.")
    }
}

/// El texto «NA» (o «N/A»): lo que Artus pone cuando no pudo homologar. Un valor nulo, vacío,
/// «NULL» o `*NA` no es de este criterio.
pub fn es_na(valor: Option<&str>) -> bool {
    valor.is_some_and(|texto| matches!(texto.trim().to_uppercase().as_str(), "NA" | "N/A"))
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

    const COMPLETA: [Option<&str>; 7] = [
        Some("BMW"),
        Some("BMW Interlomas"),
        Some("Sedan"),
        Some("320i"),
        Some("Menudeo"),
        Some("BMW"),
        Some("WBA8E9C50JA123456"),
    ];

    fn fila(servidor: &str, valores: [Option<&str>; 7]) -> Vec<Option<String>> {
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
        // Servidor A: tipo de venta con NA => 6 de 7 => 8.57.
        let mut con_na = COMPLETA;
        con_na[4] = Some("NA");
        let filas = vec![fila("A", con_na), fila("B", COMPLETA)];
        let veredicto = homologacion(&filas, &dms(&[("A", "X"), ("B", "X")]));
        let servidores = &veredicto.dms[0].servidores;
        let a = servidores.iter().find(|s| s.servidor == "A").expect("servidor A");
        let b = servidores.iter().find(|s| s.servidor == "B").expect("servidor B");
        assert_eq!(a.calificacion, 5.0);
        assert_eq!(b.calificacion, 10.0);
    }

    #[test]
    fn el_dms_es_el_promedio_de_sus_servidores() {
        // Servidor A completo (10) y servidor B sin ningún ítem (0) en el mismo DMS => 5.
        let filas = vec![fila("A", COMPLETA), fila("B", [Some("NA"); 7])];
        let veredicto = homologacion(&filas, &dms(&[("A", "X"), ("B", "X")]));
        assert_eq!(veredicto.dms[0].calificacion, 7.5);
        assert_eq!(veredicto.calificacion, 7.5);
    }

    #[test]
    fn el_cubo_es_el_promedio_de_sus_dms() {
        // DMS X: servidor A completo => 10. DMS Y: servidor B todo NA => 0. Cubo = 5.
        let filas = vec![fila("A", COMPLETA), fila("B", [Some("NA"); 7])];
        let veredicto = homologacion(&filas, &dms(&[("A", "X"), ("B", "Y")]));
        assert_eq!(veredicto.dms.len(), 2);
        assert_eq!(veredicto.calificacion, 7.5);
    }

    #[test]
    fn na_en_minusculas_o_como_n_a_cuenta_como_na() {
        let mut con_minusculas = COMPLETA;
        con_minusculas[3] = Some("na");
        let mut con_diagonal = COMPLETA;
        con_diagonal[5] = Some("n/a");
        let filas = vec![fila("A", con_minusculas), fila("B", con_diagonal)];
        let veredicto = homologacion(&filas, &dms(&[("A", "X"), ("B", "X")]));
        // Cada servidor pierde un ítem: 8.57 y 8.57 => DMS 8.57.
        assert_eq!(veredicto.dms[0].calificacion, 5.0);
    }

    #[test]
    fn nulo_vacio_null_y_star_na_no_son_na_de_homologacion() {
        // Eso lo califica el criterio de nulos: aquí no se penaliza dos veces.
        let mut con_nulo = COMPLETA;
        con_nulo[3] = None;
        let mut con_vacio = COMPLETA;
        con_vacio[2] = Some("  ");
        let mut con_texto_null = COMPLETA;
        con_texto_null[3] = Some("null");
        let mut con_star_na = COMPLETA;
        con_star_na[0] = Some("*NA");
        let filas = vec![
            fila("A", con_nulo),
            fila("B", con_vacio),
            fila("C", con_texto_null),
            fila("D", con_star_na),
        ];
        let veredicto = homologacion(&filas, &dms(&[("A", "X"), ("B", "X"), ("C", "X"), ("D", "X")]));
        assert_eq!(veredicto.calificacion, 10.0);
    }

    #[test]
    fn el_detalle_de_homologacion_dice_el_cliente_y_las_unidades_donde_salio_el_vin_na() {
        // KIA Tlahuac: el cliente «NA» con VIN «NA» (2 unidades). Fila: servidor, 7 dimensiones, cliente y unidades.
        let mut vin_na = fila("KIA Tlahuac", COMPLETA);
        vin_na[7] = Some("NA".to_string());
        vin_na.push(Some("NA".to_string()));
        vin_na.push(Some("2".to_string()));
        let veredicto = homologacion(&[vin_na], &dms(&[("KIA Tlahuac", "BPRO")]));
        let kia = &veredicto.dms[0].servidores[0];
        let vin = kia.items.iter().find(|i| i.dimension == "VIN").expect("VIN");
        assert_eq!(vin.ejemplos, vec!["«NA» en Cliente «NA» (2 unidades)".to_string()]);
        assert!(kia.nota.contains("VIN (1 fila): «NA» en Cliente «NA» (2 unidades)"), "nota: {}", kia.nota);
    }

    #[test]
    fn un_vin_na_es_un_error_de_homologacion() {
        // Captura de BYD Interlomas: el VIN «NA» (2 unidades, Menudeo) es un NA de homologación.
        let mut vin_na = COMPLETA;
        vin_na[6] = Some("NA");
        let filas = vec![fila("BYD Interlomas", vin_na), fila("BMW", COMPLETA)];
        let veredicto = homologacion(&filas, &dms(&[("BYD Interlomas", "X"), ("BMW", "X")]));

        let servidores = &veredicto.dms[0].servidores;
        let byd = servidores.iter().find(|s| s.servidor == "BYD Interlomas").expect("BYD");
        let vin = byd.items.iter().find(|i| i.dimension == "VIN").expect("VIN");
        assert_eq!((vin.filas_con_na, vin.cumple), (1, false));
        assert_eq!(byd.calificacion, 5.0);
        assert!(byd.nota.contains("VIN (1 fila): «NA»"), "nota: {}", byd.nota);
        assert_eq!(veredicto.motivo, "1 de 2 servidores tienen NA en alguna dimensión.");
    }

    #[test]
    fn el_detalle_dice_en_que_dimension_esta_el_na_y_que_valor_se_encontro() {
        // BYD Interlomas: la versión viene como «NA» en dos filas y el tipo de venta en una.
        let mut fila_uno = COMPLETA;
        fila_uno[3] = Some("NA");
        let mut fila_dos = COMPLETA;
        fila_dos[3] = Some("NA");
        fila_dos[4] = Some("N/A");
        let filas = vec![fila("BYD Interlomas", fila_uno), fila("BYD Interlomas", fila_dos), fila("BMW", COMPLETA)];
        let veredicto = homologacion(&filas, &dms(&[("BYD Interlomas", "X"), ("BMW", "X")]));

        let servidores = &veredicto.dms[0].servidores;
        let byd = servidores.iter().find(|s| s.servidor == "BYD Interlomas").expect("BYD");
        let version = byd.items.iter().find(|i| i.dimension == "Versión").expect("Versión");
        assert_eq!((version.filas_con_na, version.cumple), (2, false));
        assert_eq!(version.valores_encontrados, vec!["NA".to_string()]);
        assert_eq!(byd.calificacion, 5.0);
        assert!(
            byd.nota.contains("Versión (2 filas): «NA»") && byd.nota.contains("Tipo de venta (1 fila): «N/A»"),
            "nota: {}",
            byd.nota
        );
        assert_eq!(veredicto.motivo, "1 de 2 servidores tienen NA en alguna dimensión.");

        let bmw = servidores.iter().find(|s| s.servidor == "BMW").expect("BMW");
        assert!(bmw.nota.contains("ninguna de sus 7 dimensiones tiene NA"), "nota: {}", bmw.nota);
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
