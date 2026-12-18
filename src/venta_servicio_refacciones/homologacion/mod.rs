//! Criterio de homologación del cubo «Venta Servicio y Refacciones».
//!
//! Por cada servidor (Company), las dimensiones siguientes no deben tener NA: Compañía (DSC_30044),
//! Sucursal (DSC_30001), Marca sucursal (sub-atributo de sucursal), Clase Tipo Orden (DSC_30067),
//! Sub tipo venta (DSC_30058) y Tipo venta Serv/Most (DSC_30057). Cada dimensión es un ítem: cumple si
//! ninguna fila del servidor en el periodo tiene NA en ella. Solo se evalúan las filas con Venta ($) distinta de 0.
//!
//! Excepción: en Sub tipo venta el «NA» es un valor válido (lo valida el criterio de nulos con su lista de valores
//! permitidos), así que ahí no cuenta como error.
//!
//! Aquí solo cuenta el texto «NA» (o «N/A»). Un valor nulo, vacío, «NULL» o `*NA` no es de este criterio.
//!
//! Calificación en tres niveles:
//! - Servidor, todo o nada: 10 si todas sus dimensiones cumplen; 5 si alguna tiene NA.
//! - DMS: promedio de sus servidores.
//! - Cubo: promedio de sus DMS.
//!
//! Comparte los tipos de resultado con la homologación de Venta Autos (`ItemDeHomologacion`, `Veredicto`), así que
//! el archivo de salida es el mismo. La regla es pura: recibe las filas ya leídas (ver [`filas`]).

use std::collections::BTreeMap;

use chrono::NaiveDate;
use reqwest::Client;

use crate::artus::INDICADOR_DE_VENTA;
use crate::lectura::leer_completa_con_indicador;
use crate::venta_autos::homologacion::{
    CALIFICACION_CON_FALLA, CALIFICACION_MAXIMA, DmsHomologacion, Hallazgo, ItemDeHomologacion, ServidorHomologacion,
    Veredicto, celda, contexto_de, detalle_de_dimensiones, unidades_de_fila,
};

/// Dimensiones del criterio: (slug en Artus, nombre para mostrar).
pub const DIMENSIONES: [(&str, &str); 6] = [
    ("companias", "Compañía"),
    ("sucursal", "Sucursal"),
    ("marca-sucursal", "Marca sucursal"),
    ("clase-tipo-orden", "Clase Tipo Orden"),
    ("sub-tipo-venta", "Sub tipo venta"),
    ("tipo-venta-serv-most", "Tipo venta Serv/Most"),
];

/// Dimensión donde «NA» es un valor válido.
pub const DIMENSION_CON_NA_PERMITIDO: &str = "sub-tipo-venta";

const SIN_SERVIDOR: &str = "(sin servidor)";
const SIN_DMS: &str = "(sin DMS)";

/// Las dimensiones del criterio que el cubo sí tiene y las que no. Las ausentes no se evalúan, pero se anotan en
/// la nota y en el detalle: no convierten el criterio en «sin evaluar».
pub fn dimensiones_disponibles(del_cubo: &[String]) -> (Vec<(&'static str, &'static str)>, Vec<&'static str>) {
    let mut presentes = Vec::new();
    let mut omitidas = Vec::new();
    for (slug, nombre) in DIMENSIONES {
        let real = crate::artus::slug_en_cubo(slug);
        if del_cubo.iter().any(|existente| existente == &real) {
            presentes.push((slug, nombre));
        } else {
            omitidas.push(nombre);
        }
    }
    (presentes, omitidas)
}

/// Lee Venta ($) por servidor y por cada dimensión indicada (en ese orden), entre `desde` y `hasta`.
/// Devuelve solo las filas con venta distinta de 0, cada una con su venta como texto al final, y si la lectura
/// quedó completa. Un valor vacío o nulo llega como `None`.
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
    filas_de_dimensiones(http, direccion_api, token, clave_del_cubo, dimension_de_servidor, desde, hasta, &DIMENSIONES).await
}

/// Igual que [`filas`] pero solo con las dimensiones que el cubo tiene ([`dimensiones_disponibles`]).
#[allow(clippy::too_many_arguments)]
pub async fn filas_de_dimensiones(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
    dimensiones_del_criterio: &[(&str, &str)],
) -> Result<(Vec<Vec<Option<String>>>, bool), String> {
    let mut dimensiones: Vec<&str> = vec![dimension_de_servidor];
    dimensiones.extend(dimensiones_del_criterio.iter().map(|(slug, _)| *slug));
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

/// Califica homologación por servidor, DMS y cubo. Cada fila trae el servidor, un valor por dimensión de
/// [`DIMENSIONES`] y, al final, la venta.
#[allow(dead_code)]
pub fn homologacion(filas: &[Vec<Option<String>>], dms_de: &BTreeMap<String, String>) -> Veredicto {
    homologacion_con_dimensiones(filas, &DIMENSIONES, &[], dms_de)
}

/// Igual que [`homologacion`], pero con las dimensiones evaluadas y las omitidas por no existir en el cubo. Las
/// omitidas se agregan al detalle con `filas_evaluadas: None` y se citan en la nota y el motivo.
pub fn homologacion_con_dimensiones(
    filas: &[Vec<Option<String>>],
    dimensiones_evaluadas: &[(&str, &str)],
    omitidas: &[&str],
    dms_de: &BTreeMap<String, String>,
) -> Veredicto {
    if filas.is_empty() {
        return Veredicto {
            calificacion: 0.0,
            filas_evaluadas: 0,
            dms: Vec::new(),
            motivo: "Sin filas de Venta Servicio y Refacciones en el periodo.".to_string(),
        };
    }

    let mut por_servidor: BTreeMap<String, Vec<&Vec<Option<String>>>> = BTreeMap::new();
    for fila in filas {
        let servidor = fila.first().cloned().flatten().unwrap_or_else(|| SIN_SERVIDOR.to_string());
        por_servidor.entry(servidor).or_default().push(fila);
    }

    let columna_venta = dimensiones_evaluadas.len() + 1;
    let mut por_dms: BTreeMap<String, Vec<ServidorHomologacion>> = BTreeMap::new();
    for (servidor, filas_del_servidor) in por_servidor {
        let filas_evaluadas = filas_del_servidor.len() as i64;
        let mut items: Vec<ItemDeHomologacion> = dimensiones_evaluadas
            .iter()
            .enumerate()
            .map(|(posicion, (_, nombre))| {
                let problemas: Vec<Hallazgo> = filas_del_servidor
                    .iter()
                    .filter_map(|fila| {
                        let valor = celda(fila, posicion + 1);
                        let exenta = dimensiones_evaluadas[posicion].0 == DIMENSION_CON_NA_PERMITIDO;
                        (!exenta && es_na(valor)).then(|| Hallazgo {
                            valor: valor.unwrap_or_default().trim().to_string(),
                            contexto: contexto_de(&[], nombre),
                            unidades: unidades_de_fila(fila, columna_venta),
                        })
                    })
                    .collect();
                ItemDeHomologacion::desde_problemas(nombre, &problemas, filas_evaluadas)
            })
            .collect();
        for nombre in omitidas {
            items.push(ItemDeHomologacion {
                dimension: (*nombre).to_string(),
                filas_con_na: 0,
                cumple: true,
                valores_encontrados: Vec::new(),
                ejemplos: Vec::new(),
                filas_evaluadas: None,
            });
        }

        let cumplen = items.iter().filter(|item| item.cumple).count();
        let calificacion = if cumplen == items.len() { CALIFICACION_MAXIMA } else { CALIFICACION_CON_FALLA };
        let nota = nota_del_servidor(&servidor, calificacion, &items, dimensiones_evaluadas.len(), omitidas);
        let dms = dms_de.get(&servidor).cloned().unwrap_or_else(|| SIN_DMS.to_string());
        por_dms.entry(dms).or_default().push(ServidorHomologacion { servidor, calificacion, items, nota, filas_evaluadas });
    }

    let dms: Vec<DmsHomologacion> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let calificaciones: Vec<f64> = servidores.iter().map(|s| s.calificacion).collect();
            DmsHomologacion { dms: nombre, calificacion: promedio(&calificaciones), servidores }
        })
        .collect();
    let calificaciones_de_dms: Vec<f64> = dms.iter().map(|d| d.calificacion).collect();
    let calificacion = promedio(&calificaciones_de_dms);

    let total: usize = dms.iter().map(|d| d.servidores.len()).sum();
    let con_na = dms
        .iter()
        .flat_map(|d| d.servidores.iter())
        .filter(|s| s.items.iter().any(|item| !item.cumple))
        .count();
    let motivo = if omitidas.is_empty() {
        if con_na == 0 {
            format!("Los {total} servidores cumplen las {} dimensiones.", dimensiones_evaluadas.len())
        } else {
            format!("{con_na} de {total} servidores tienen NA en alguna dimensión.")
        }
    } else if con_na == 0 {
        format!(
            "Los {total} servidores cumplen las {} dimensiones evaluadas. No se evaluó {}: el cubo no las tiene.",
            dimensiones_evaluadas.len(),
            omitidas.join(", ")
        )
    } else {
        format!(
            "{con_na} de {total} servidores tienen NA en alguna dimensión evaluada. No se evaluó {}: el cubo no las tiene.",
            omitidas.join(", ")
        )
    };
    Veredicto { calificacion, filas_evaluadas: filas.len(), dms, motivo }
}

fn nota_del_servidor(
    servidor: &str,
    calificacion: f64,
    items: &[ItemDeHomologacion],
    evaluadas: usize,
    omitidas: &[&str],
) -> String {
    let detalle = detalle_de_dimensiones(items);
    let sin_evaluar = if omitidas.is_empty() {
        String::new()
    } else {
        format!(" No se evaluó {}: el cubo no las tiene.", omitidas.join(", "))
    };
    if detalle.is_empty() {
        format!(
            "El servidor {servidor} sacó {calificacion:.2}: ninguna de sus {evaluadas} dimensiones tiene NA.{sin_evaluar}"
        )
    } else {
        format!("El servidor {servidor} sacó {calificacion:.2} porque tiene NA en: {detalle}.{sin_evaluar}")
    }
}

/// El texto «NA» (o «N/A»). Nulo, vacío, «NULL» o `*NA` no son de este criterio.
fn es_na(valor: Option<&str>) -> bool {
    valor.is_some_and(|texto| matches!(texto.trim().to_uppercase().as_str(), "NA" | "N/A"))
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
        [Some("Taller Norte"), Some("Sucursal 1"), Some("VW"), Some("Mecánica"), Some("Mostrador"), Some("Servicio")];

    fn fila(servidor: &str, valores: [Option<&str>; 6], venta: &str) -> Vec<Option<String>> {
        let mut r = vec![Some(servidor.to_string())];
        r.extend(valores.iter().map(|v| v.map(str::to_string)));
        r.push(Some(venta.to_string()));
        r
    }

    fn dms(pares: &[(&str, &str)]) -> BTreeMap<String, String> {
        pares.iter().map(|(s, d)| (s.to_string(), d.to_string())).collect()
    }

    #[test]
    fn son_las_seis_dimensiones_de_la_rubrica() {
        let nombres: Vec<&str> = DIMENSIONES.iter().map(|(_, n)| *n).collect();
        assert_eq!(
            nombres,
            ["Compañía", "Sucursal", "Marca sucursal", "Clase Tipo Orden", "Sub tipo venta", "Tipo venta Serv/Most"]
        );
    }

    #[test]
    fn sin_na_vale_diez() {
        let v = homologacion(&[fila("A", COMPLETA, "100")], &dms(&[("A", "X")]));
        assert_eq!(v.calificacion, 10.0);
        assert!(v.dms[0].servidores[0].nota.contains("ninguna de sus 6 dimensiones"));
    }

    #[test]
    fn un_na_baja_solo_ese_servidor_y_la_nota_dice_donde() {
        let mut con_na = COMPLETA;
        con_na[3] = Some("NA");
        let v = homologacion(&[fila("A", con_na, "250"), fila("B", COMPLETA, "10")], &dms(&[("A", "X"), ("B", "X")]));
        let servidores = &v.dms[0].servidores;
        let a = servidores.iter().find(|s| s.servidor == "A").unwrap();
        let b = servidores.iter().find(|s| s.servidor == "B").unwrap();
        assert_eq!((a.calificacion, b.calificacion), (5.0, 10.0));
        assert!(a.nota.contains("Clase Tipo Orden (1 fila): «NA» (250 unidades)"), "nota: {}", a.nota);
        assert_eq!(v.motivo, "1 de 2 servidores tienen NA en alguna dimensión.");
    }

    #[test]
    fn nulo_vacio_null_y_star_na_no_son_na_de_homologacion() {
        let mut raro = COMPLETA;
        raro[0] = None;
        raro[1] = Some("  ");
        raro[2] = Some("null");
        raro[3] = Some("*NA");
        assert_eq!(homologacion(&[fila("A", raro, "5")], &dms(&[("A", "X")])).calificacion, 10.0);
    }

    #[test]
    fn sub_tipo_venta_es_la_excepcion_del_na() {
        let mut c = COMPLETA;
        c[4] = Some("NA");
        assert_eq!(homologacion(&[fila("A", c, "5")], &dms(&[("A", "X")])).calificacion, 10.0);
        let mut d = COMPLETA;
        d[3] = Some("NA");
        assert_eq!(homologacion(&[fila("A", d, "5")], &dms(&[("A", "X")])).calificacion, 5.0);
    }

    #[test]
    fn na_como_n_a_o_en_minusculas_cuenta() {
        let mut uno = COMPLETA;
        uno[3] = Some("n/a");
        assert_eq!(homologacion(&[fila("A", uno, "5")], &dms(&[("A", "X")])).calificacion, 5.0);
    }

    #[test]
    fn sin_filas_vale_cero() {
        assert_eq!(homologacion(&[], &BTreeMap::new()).calificacion, 0.0);
    }

    #[test]
    fn una_dimension_ausente_se_omite_y_se_anota() {
        let evaluadas: [(&str, &str); 5] = [DIMENSIONES[0], DIMENSIONES[1], DIMENSIONES[3], DIMENSIONES[4], DIMENSIONES[5]];
        let sin_marca: [Option<&str>; 5] = [Some("Taller Norte"), Some("Sucursal 1"), Some("Mecánica"), Some("Mostrador"), Some("Servicio")];
        let mut fila: Vec<Option<String>> = vec![Some("A".to_string())];
        fila.extend(sin_marca.iter().map(|v| v.map(str::to_string)));
        fila.push(Some("100".to_string()));
        let v = homologacion_con_dimensiones(&[fila], &evaluadas, &["Marca sucursal"], &dms(&[("A", "X")]));
        assert_eq!(v.calificacion, 10.0);
        let servidor = &v.dms[0].servidores[0];
        assert!(servidor.nota.contains("No se evaluó Marca sucursal"), "{}", servidor.nota);
        assert!(v.motivo.contains("5 dimensiones evaluadas"), "{}", v.motivo);
        let omitida = servidor.items.iter().find(|i| i.dimension == "Marca sucursal").expect("ítem anotado");
        assert!(omitida.cumple);
        assert_eq!(omitida.filas_evaluadas, None);
        assert_eq!(servidor.items.len(), 6);
    }
}
