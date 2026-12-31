//! Criterio de nulos, NA o vacíos del cubo «Venta Servicio y Refacciones».
//!
//! Por cada servidor, las dimensiones siguientes no deben tener NULL, `*NA` ni vacíos: Compañía, Sucursal,
//! Cliente, Tipo de vehículo, Tipo venta Serv/Most y Sub tipo venta. «NULL» vale como valor nulo y también como
//! el texto «NULL». Además:
//! - Tipo venta Serv/Most solo permite SERVICIO, REFACCIONES, MOSTRADOR y HOJALATERIA.
//! - Sub tipo venta solo permite NA, MANO OBRA, TOT y REFACCION (aquí «NA» sin asterisco sí es válido).
//!
//! Solo se evalúan las filas con Venta ($) distinta de 0. Cada dimensión es un ítem: cumple si ninguna fila del
//! servidor en el periodo falla en ella.
//!
//! Calificación: servidor todo o nada (10 si todo cumple, 5 si algo falla); DMS y cubo promedian.
//! Comparte los tipos de resultado con Venta Autos, así que el archivo de salida es el mismo.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use reqwest::Client;

use crate::artus::INDICADOR_DE_VENTA;
use futures_util::stream::{self, StreamExt};

use crate::lectura::{SIMULTANEAS, leer_completa_con_indicador, leer_completa_con_indicador_y_servidores, leer_de_la_base};
use crate::venta_autos::homologacion::{
    Hallazgo, ItemDeHomologacion, VALOR_VACIO, celda, contexto_de, detalle_de_dimensiones, unidades_de_fila,
};
pub use crate::venta_autos::nulls_na_vacios::{
    CALIFICACION_CON_FALLA, CALIFICACION_MAXIMA, DmsNulls, ServidorNulls, Veredicto,
};

/// Dimensiones del criterio: (slug en Artus, nombre para mostrar).
pub const DIMENSIONES: [(&str, &str); 6] = [
    ("companias", "Compañía"),
    ("sucursal", "Sucursal"),
    ("clientes", "Cliente"),
    ("tipo-de-vehiculo", "Tipo de vehículo"),
    ("tipo-venta-serv-most", "Tipo venta Serv/Most"),
    ("sub-tipo-venta", "Sub tipo venta"),
];

/// Valores permitidos en Tipo venta Serv/Most.
pub const VALORES_TIPO_VENTA: [&str; 4] = ["SERVICIO", "REFACCIONES", "MOSTRADOR", "HOJALATERIA"];
/// Valores permitidos en Sub tipo venta.
pub const VALORES_SUB_TIPO_VENTA: [&str; 4] = ["NA", "MANO OBRA", "TOT", "REFACCION"];

const SIN_SERVIDOR: &str = "(sin servidor)";
const SIN_DMS: &str = "(sin DMS)";

/// Lee Venta ($) por servidor y por cada dimensión de [`DIMENSIONES`], solo filas con venta distinta de 0; la venta
/// va como texto al final de cada fila. Devuelve también si la lectura quedó completa.
#[allow(dead_code)]
pub async fn filas(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<Vec<Option<String>>>, bool), String> {
    let mut dimensiones: Vec<&str> = vec![dimension_de_servidor];
    dimensiones.extend(DIMENSIONES.iter().map(|(slug, _)| *slug));
    let lectura =
        leer_completa_con_indicador(http, direccion_api, token, clave_del_cubo, INDICADOR_DE_VENTA, &dimensiones, desde, hasta)
            .await?;
    let filas = lectura
        .filas
        .into_iter()
        .filter(|fila| fila.unidades.abs() > 1e-9)
        .map(|fila| {
            let mut valores = fila.valores;
            valores.push(Some(fila.unidades.to_string()));
            valores
        })
        .collect();
    Ok((filas, lectura.completa))
}

/// Lo leído para una dimensión: sus filas (servidor, valor de la dimensión, venta) y si la lectura fue exacta.
#[derive(Debug, Clone)]
pub struct LecturaDeDimension {
    /// Posición de la dimensión dentro de [`DIMENSIONES`].
    pub posicion: usize,
    pub filas: Vec<(Option<String>, Option<String>, f64)>,
    pub completa: bool,
}

/// Lee cada dimensión por separado sobre Venta ($) del mes, solo con servidor y esa dimensión. Leer las seis
/// juntas topa con las 5000 filas de Artus; por dimensión cada consulta cabe (y `clientes`, que no cabe, se reparte
/// por servidor usando los servidores ya conocidos).
#[allow(clippy::too_many_arguments)]
pub async fn filas_por_dimension(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
    servidores: &[String],
) -> Result<(Vec<LecturaDeDimension>, bool), String> {
    // Cada dimensión es una lectura aparte: se piden en paralelo, en el orden de DIMENSIONES.
    let lecturas: Vec<Result<LecturaDeDimension, String>> = stream::iter(
        DIMENSIONES
            .iter()
            .enumerate()
            .map(|(posicion, (slug, _))| leer_una_dimension(http, direccion_api, token, clave_del_cubo, dimension_de_servidor, slug, posicion, desde, hasta, servidores)),
    )
    .buffered(SIMULTANEAS)
    .collect()
    .await;

    let mut resultado = Vec::new();
    let mut completa = true;
    for lectura in lecturas {
        let lectura = lectura?;
        completa &= lectura.completa;
        resultado.push(lectura);
    }
    Ok((resultado, completa))
}

/// Una dimensión de nulos. Si la base temporal la trae (servidor + dimensión sobre Venta $), sale de ahí; si no, se
/// consulta a Artus, repartiendo por servidor si la lectura se corta.
#[allow(clippy::too_many_arguments)]
async fn leer_una_dimension(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    slug: &str,
    posicion: usize,
    desde: NaiveDate,
    hasta: NaiveDate,
    servidores: &[String],
) -> Result<LecturaDeDimension, String> {
    let dimensiones = [dimension_de_servidor, slug];
    let lectura = match leer_de_la_base(clave_del_cubo, &dimensiones, INDICADOR_DE_VENTA, desde, hasta) {
        Some(de_la_base) => de_la_base,
        None => {
            leer_completa_con_indicador_y_servidores(
                http, direccion_api, token, clave_del_cubo, INDICADOR_DE_VENTA, &dimensiones, desde, hasta, servidores,
            )
            .await?
        }
    };
    let filas = lectura
        .filas
        .into_iter()
        .map(|fila| (fila.valores.first().cloned().flatten(), fila.valores.get(1).cloned().flatten(), fila.unidades))
        .collect();
    Ok(LecturaDeDimension { posicion, filas, completa: lectura.completa })
}

/// Califica nulos, NA o vacíos a partir de la lectura por dimensión. Une por servidor los hallazgos de cada
/// dimensión: el servidor saca 10 si ninguna tiene problema y 5 si alguna lo tiene.
pub fn nulls_por_dimension(lecturas: &[LecturaDeDimension], dms_de: &BTreeMap<String, String>) -> Veredicto {
    if lecturas.iter().all(|lectura| lectura.filas.is_empty()) {
        return Veredicto {
            calificacion: 0.0,
            dms: Vec::new(),
            motivo: "Sin filas de Venta Servicio y Refacciones en el periodo.".to_string(),
        };
    }
    struct Acumulado {
        hallazgos: Vec<Vec<Hallazgo>>,
        filas: Vec<i64>,
    }
    let mut por_servidor: BTreeMap<String, Acumulado> = BTreeMap::new();
    for lectura in lecturas {
        for (servidor, valor, venta) in &lectura.filas {
            if venta.abs() <= 1e-9 {
                continue;
            }
            let servidor = servidor.clone().unwrap_or_else(|| SIN_SERVIDOR.to_string());
            let acumulado = por_servidor.entry(servidor).or_insert_with(|| Acumulado {
                hallazgos: vec![Vec::new(); DIMENSIONES.len()],
                filas: vec![0; DIMENSIONES.len()],
            });
            let posicion = lectura.posicion;
            if posicion >= DIMENSIONES.len() {
                continue;
            }
            acumulado.filas[posicion] += 1;
            if let Some(problema) = problema(posicion, valor.as_deref()) {
                acumulado.hallazgos[posicion].push(Hallazgo {
                    valor: problema,
                    contexto: contexto_de(&[], DIMENSIONES[posicion].1),
                    unidades: Some(*venta),
                });
            }
        }
    }

    let mut por_dms: BTreeMap<String, Vec<ServidorNulls>> = BTreeMap::new();
    for (servidor, acumulado) in por_servidor {
        let filas_evaluadas = acumulado.filas.iter().copied().max().unwrap_or(0);
        let items: Vec<ItemDeHomologacion> = DIMENSIONES
            .iter()
            .enumerate()
            .map(|(posicion, (_, nombre))| {
                ItemDeHomologacion::desde_problemas(nombre, &acumulado.hallazgos[posicion], acumulado.filas[posicion])
            })
            .collect();
        let cumplen = items.iter().filter(|item| item.cumple).count();
        let calificacion = if cumplen == items.len() { CALIFICACION_MAXIMA } else { CALIFICACION_CON_FALLA };
        let nota = nota_del_servidor(&servidor, calificacion, &items);
        let dms = dms_de.get(&servidor).cloned().unwrap_or_else(|| SIN_DMS.to_string());
        por_dms.entry(dms).or_default().push(ServidorNulls { servidor, calificacion, items, nota, filas_evaluadas });
    }

    let dms: Vec<DmsNulls> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let notas: Vec<f64> = servidores.iter().map(|s| s.calificacion).collect();
            DmsNulls { dms: nombre, calificacion: promedio(&notas), servidores }
        })
        .collect();
    let notas: Vec<f64> = dms.iter().map(|d| d.calificacion).collect();
    let calificacion = promedio(&notas);
    let total: usize = dms.iter().map(|d| d.servidores.len()).sum();
    let con_falla = dms.iter().flat_map(|d| &d.servidores).filter(|s| s.items.iter().any(|i| !i.cumple)).count();
    let motivo = if con_falla == 0 {
        format!("Los {total} servidores no tienen nulos, *NA ni vacíos en las {} dimensiones.", DIMENSIONES.len())
    } else {
        format!("{con_falla} de {total} servidores tienen nulos, *NA, vacíos o valores no permitidos.")
    };
    Veredicto { calificacion, dms, motivo }
}

/// Califica nulos, NA o vacíos por servidor, DMS y cubo. Cada fila trae el servidor, un valor por dimensión de
/// [`DIMENSIONES`] y, al final, la venta.
#[allow(dead_code)]
pub fn nulls_na_vacios(filas: &[Vec<Option<String>>], dms_de: &BTreeMap<String, String>) -> Veredicto {
    if filas.is_empty() {
        return Veredicto {
            calificacion: 0.0,
            dms: Vec::new(),
            motivo: "Sin filas de Venta Servicio y Refacciones en el periodo.".to_string(),
        };
    }
    let mut por_servidor: BTreeMap<String, Vec<&Vec<Option<String>>>> = BTreeMap::new();
    for fila in filas {
        let servidor = fila.first().cloned().flatten().unwrap_or_else(|| SIN_SERVIDOR.to_string());
        por_servidor.entry(servidor).or_default().push(fila);
    }

    let columna_venta = DIMENSIONES.len() + 1;
    let columna_cliente = DIMENSIONES.iter().position(|(slug, _)| *slug == "clientes").map(|p| p + 1).unwrap_or(0);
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
                        let valor = problema(posicion, celda(fila, posicion + 1))?;
                        Some(Hallazgo {
                            valor,
                            contexto: contexto_de(&[("Cliente", celda(fila, columna_cliente))], nombre),
                            unidades: unidades_de_fila(fila, columna_venta),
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
        por_dms.entry(dms).or_default().push(ServidorNulls { servidor, calificacion, items, nota, filas_evaluadas });
    }

    let dms: Vec<DmsNulls> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let notas: Vec<f64> = servidores.iter().map(|s| s.calificacion).collect();
            DmsNulls { dms: nombre, calificacion: promedio(&notas), servidores }
        })
        .collect();
    let notas: Vec<f64> = dms.iter().map(|d| d.calificacion).collect();
    let calificacion = promedio(&notas);
    let total: usize = dms.iter().map(|d| d.servidores.len()).sum();
    let con_falla = dms.iter().flat_map(|d| &d.servidores).filter(|s| s.items.iter().any(|i| !i.cumple)).count();
    let motivo = if con_falla == 0 {
        format!("Los {total} servidores no tienen nulos, *NA ni vacíos en las {} dimensiones.", DIMENSIONES.len())
    } else {
        format!("{con_falla} de {total} servidores tienen nulos, *NA, vacíos o valores no permitidos.")
    };
    Veredicto { calificacion, dms, motivo }
}

fn nota_del_servidor(servidor: &str, calificacion: f64, items: &[ItemDeHomologacion]) -> String {
    let detalle = detalle_de_dimensiones(items);
    if detalle.is_empty() {
        format!("El servidor {servidor} sacó {calificacion:.2}: ninguna de sus {} dimensiones tiene nulos, *NA ni vacíos.", items.len())
    } else {
        format!("El servidor {servidor} sacó {calificacion:.2} porque tiene nulos, *NA, vacíos o valores no permitidos en: {detalle}.")
    }
}

/// Mayúsculas y sin acentos, para comparar con los valores permitidos.
fn normalizado(texto: &str) -> String {
    texto
        .trim()
        .to_uppercase()
        .chars()
        .map(|c| match c {
            'Á' => 'A',
            'É' => 'E',
            'Í' => 'I',
            'Ó' => 'O',
            'Ú' | 'Ü' => 'U',
            otro => otro,
        })
        .collect()
}

/// El valor con el que falla la dimensión, o `None` si cumple: vacío o nulo, el texto «NULL» o `*NA`; y en
/// Tipo venta Serv/Most y Sub tipo venta, cualquier valor fuera de su lista permitida.
fn problema(posicion: usize, valor: Option<&str>) -> Option<String> {
    let Some(texto) = valor else {
        return Some(VALOR_VACIO.to_string());
    };
    let recortado = texto.trim();
    let limpio = normalizado(recortado);
    if limpio.is_empty() {
        return Some(VALOR_VACIO.to_string());
    }
    if matches!(limpio.as_str(), "NULL" | "*NA") {
        return Some(recortado.to_string());
    }
    let permitidos: &[&str] = match DIMENSIONES[posicion].0 {
        "tipo-venta-serv-most" => &VALORES_TIPO_VENTA,
        "sub-tipo-venta" => &VALORES_SUB_TIPO_VENTA,
        _ => return None,
    };
    (!permitidos.contains(&limpio.as_str())).then(|| recortado.to_string())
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

    const COMPLETA: [Option<&str>; 6] =
        [Some("Taller"), Some("Sucursal 1"), Some("Cliente Uno"), Some("Sedan"), Some("SERVICIO"), Some("MANO OBRA")];

    fn fila(servidor: &str, valores: [Option<&str>; 6]) -> Vec<Option<String>> {
        let mut r = vec![Some(servidor.to_string())];
        r.extend(valores.iter().map(|v| v.map(str::to_string)));
        r.push(Some("100".to_string()));
        r
    }

    fn dms(pares: &[(&str, &str)]) -> BTreeMap<String, String> {
        pares.iter().map(|(s, d)| (s.to_string(), d.to_string())).collect()
    }

    fn calificacion_con(posicion: usize, valor: Option<&str>) -> f64 {
        let mut v = COMPLETA;
        v[posicion] = valor;
        nulls_na_vacios(&[fila("A", v)], &dms(&[("A", "X")])).calificacion
    }

    #[test]
    fn sin_fallas_vale_diez() {
        assert_eq!(nulls_na_vacios(&[fila("A", COMPLETA)], &dms(&[("A", "X")])).calificacion, 10.0);
    }

    #[test]
    fn nulo_vacio_null_y_star_na_fallan_en_cualquier_dimension() {
        for posicion in 0..6 {
            for malo in [None, Some("  "), Some("null"), Some("*NA")] {
                assert_eq!(calificacion_con(posicion, malo), 5.0, "posición {posicion}, valor {malo:?}");
            }
        }
    }

    #[test]
    fn tipo_venta_solo_permite_los_cuatro_valores() {
        for bueno in ["SERVICIO", "refacciones", "Mostrador", "HOJALATERÍA", "hojalateria"] {
            assert_eq!(calificacion_con(4, Some(bueno)), 10.0, "{bueno}");
        }
        assert_eq!(calificacion_con(4, Some("OTRO")), 5.0);
        assert_eq!(calificacion_con(4, Some("NA")), 5.0);
    }

    #[test]
    fn sub_tipo_venta_solo_permite_na_mano_obra_tot_y_refaccion() {
        for bueno in ["NA", "MANO OBRA", "TOT", "REFACCION", "na"] {
            assert_eq!(calificacion_con(5, Some(bueno)), 10.0, "{bueno}");
        }
        assert_eq!(calificacion_con(5, Some("PINTURA")), 5.0);
        assert_eq!(calificacion_con(5, Some("*NA")), 5.0);
    }

    #[test]
    fn el_na_en_otras_dimensiones_es_de_homologacion_no_de_este_criterio() {
        assert_eq!(calificacion_con(0, Some("NA")), 10.0);
    }

    #[test]
    fn la_nota_dice_la_dimension_el_valor_y_el_cliente() {
        let mut v = COMPLETA;
        v[4] = Some("OTRO");
        let r = nulls_na_vacios(&[fila("A", v)], &dms(&[("A", "X")]));
        let nota = &r.dms[0].servidores[0].nota;
        assert!(nota.contains("Tipo venta Serv/Most (1 fila): «OTRO» en Cliente «Cliente Uno» (100 unidades)"), "{nota}");
    }

    #[test]
    fn sin_filas_vale_cero() {
        assert_eq!(nulls_na_vacios(&[], &BTreeMap::new()).calificacion, 0.0);
    }

    fn lectura(posicion: usize, filas: &[(&str, Option<&str>, f64)]) -> LecturaDeDimension {
        LecturaDeDimension {
            posicion,
            filas: filas
                .iter()
                .map(|(servidor, valor, venta)| (Some(servidor.to_string()), valor.map(str::to_string), *venta))
                .collect(),
            completa: true,
        }
    }

    #[test]
    fn por_dimension_un_cliente_na_baja_al_servidor_correcto() {
        let lecturas = vec![
            lectura(0, &[("A", Some("Taller"), 100.0), ("B", Some("Taller"), 50.0)]),
            lectura(1, &[("A", Some("Suc 1"), 100.0), ("B", Some("Suc 2"), 50.0)]),
            lectura(2, &[("A", Some("*NA"), 100.0), ("B", Some("Cliente"), 50.0)]),
            lectura(3, &[("A", Some("Sedan"), 100.0)]),
            lectura(4, &[("A", Some("SERVICIO"), 100.0), ("B", Some("SERVICIO"), 50.0)]),
            lectura(5, &[("A", Some("MANO OBRA"), 100.0), ("B", Some("MANO OBRA"), 50.0)]),
        ];
        let v = nulls_por_dimension(&lecturas, &dms(&[("A", "X"), ("B", "X")]));
        let a = v.dms[0].servidores.iter().find(|s| s.servidor == "A").expect("A");
        let b = v.dms[0].servidores.iter().find(|s| s.servidor == "B").expect("B");
        assert_eq!((a.calificacion, b.calificacion), (5.0, 10.0));
        assert!(a.nota.contains("Cliente"), "{}", a.nota);
        assert_eq!(v.calificacion, 7.5);
    }

    #[test]
    fn por_dimension_ignora_filas_con_venta_cero() {
        let lecturas = vec![
            lectura(0, &[("A", Some(""), 0.0)]),
            lectura(1, &[("A", Some("Suc"), 10.0)]),
        ];
        let v = nulls_por_dimension(&lecturas, &dms(&[("A", "X")]));
        assert_eq!(v.calificacion, 10.0);
    }
}
