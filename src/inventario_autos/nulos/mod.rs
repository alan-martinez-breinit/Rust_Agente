//! Criterio de nulos, NA o vacíos del cubo «Inventario Autos».
//!
//! Por cada servidor (Company), este criterio revisa **todas las dimensiones que usan los criterios de Inventario**, y
//! ninguna debe tener NULL, `*NA` ni vacíos:
//! - las propias de este criterio, que se leen juntas ([`DIMENSIONES`]): Compañía, Sucursal, Tipo de vehículo,
//!   Versión, Nuevo/usado y Marca sucursal (Compañía, Sucursal, Marca sucursal, Tipo de vehículo y Versión son también
//!   las de Homologación);
//! - el VIN (Información duplicada);
//! - los campos de fecha que revisa Formato de datos (los que traen «FECHA» en el nombre): si ese criterio baja porque
//!   un campo trae `*NA`, este baja también;
//! - la fecha de Información actualizada de la ruta del servidor (FechaFinOP o Fecha Entrada Inventario).
//!
//! Los tres últimos son [`CampoAdicional`]: se leen de uno en uno con [`leer_campo`] y se agregan como una dimensión
//! más de cada servidor. El texto «NA» (sin asterisco) es de homologación, no de este criterio. Solo se evalúan las
//! filas con existencia distinta de 0.
//!
//! Calificación todo o nada por servidor: 10 si todas sus dimensiones cumplen; 5 si alguna falla. El DMS promedia a sus
//! servidores y el cubo a sus DMS. Reutiliza los tipos y el criterio de salida de Venta Autos
//! (`crate::venta_autos::nulls_na_vacios`) y la lectura de `inventario_autos::homologacion::filas`.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use reqwest::Client;

use crate::artus::INDICADOR_DE_EXISTENCIA;
use crate::backend::normalizar;
use crate::venta_autos::homologacion::{
    Hallazgo, ItemDeHomologacion, VALOR_VACIO, celda, detalle_de_dimensiones, unidades_de_fila,
};
use crate::venta_autos::nulls_na_vacios::{
    CALIFICACION_CON_FALLA, CALIFICACION_MAXIMA, DmsNulls, ServidorNulls, Veredicto,
};

const SIN_SERVIDOR: &str = "(sin servidor)";
const SIN_DMS: &str = "(sin DMS)";

/// Dimensiones propias del criterio: (slug en Artus, nombre para mostrar). «nuevousado» también lee «nuevo-usado».
pub const DIMENSIONES: [(&str, &str); 6] = [
    ("companias", "Compañía"),
    ("sucursal", "Sucursal"),
    ("tipo-de-vehiculo", "Tipo de vehículo"),
    ("version", "Versión"),
    ("nuevousado", "Nuevo/usado"),
    ("marca-sucursal", "Marca sucursal"),
];

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Todas las dimensiones que usan los criterios de Inventario no deben tener NULL, *NA ni vacíos: Compañía, Sucursal, Tipo de vehículo, Versión, Nuevo/usado, Marca sucursal, VIN, Número Inventario, Fecha Demo, Fecha Entrada Inventario, los demás campos de fecha de Formato de datos y la fecha de Información actualizada de la ruta del servidor (FechaFinOP o Fecha Entrada Inventario). Se evalúan las filas con existencia distinta de 0 y, además, lo que Formato de datos lee de las fechas aunque la fila no tenga existencia. El servidor vale 10 si todo cumple y 5 si algo falla.";

/// Un campo que usan otros criterios de Inventario y que este también revisa: sus valores por servidor en el periodo.
#[derive(Debug, Clone)]
pub struct CampoAdicional {
    /// Nombre del campo tal como lo muestra el cubo («Fecha Demo», «VIN»).
    pub nombre: String,
    /// Sus valores: los que lee este criterio son de grupos con existencia distinta de 0; los que aporta otro criterio
    /// (ver [`sumar_campos`]) pueden venir sin ella.
    pub filas: Vec<FilaDeCampo>,
}

/// El valor de un campo en un servidor, con la existencia del grupo.
#[derive(Debug, Clone)]
pub struct FilaDeCampo {
    pub servidor: Option<String>,
    /// `None` es vacío o nulo.
    pub valor: Option<String>,
    pub unidades: f64,
}

/// Lee un campo del cubo: servidor y `slug` con el indicador de existencia, solo los grupos con existencia distinta de
/// 0 (igual que las demás dimensiones del criterio). Devuelve el campo y si la lectura quedó completa.
#[allow(clippy::too_many_arguments)]
pub async fn leer_campo(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    slug: &str,
    nombre: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(CampoAdicional, bool), String> {
    leer_campo_con_indicador(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        INDICADOR_DE_EXISTENCIA,
        dimension_de_servidor,
        slug,
        nombre,
        desde,
        hasta,
    )
    .await
}

/// Igual que [`leer_campo`] con el indicador de existencia que se indique (Inventario Refacciones lo llama `existencia`).
#[allow(clippy::too_many_arguments)]
pub async fn leer_campo_con_indicador(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    indicador: &str,
    dimension_de_servidor: &str,
    slug: &str,
    nombre: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(CampoAdicional, bool), String> {
    let lectura = crate::lectura::leer_completa_con_indicador(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        indicador,
        &[dimension_de_servidor, slug],
        desde,
        hasta,
    )
    .await?;
    let completa = lectura.completa;
    let filas = lectura
        .filas
        .into_iter()
        .filter(|fila| fila.unidades.abs() > 1e-9)
        .map(|fila| FilaDeCampo {
            servidor: fila.valores.first().cloned().flatten(),
            valor: fila.valores.get(1).cloned().flatten(),
            unidades: fila.unidades,
        })
        .collect();
    Ok((CampoAdicional { nombre: nombre.to_string(), filas }, completa))
}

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
/// valor por cada dimensión de [`DIMENSIONES`] y al final la existencia. `campos` son los demás campos que usan los
/// criterios de Inventario (VIN, fechas); cada uno cuenta como una dimensión más del servidor. `dms_de` lleva
/// servidor → DMS.
pub fn nulos(
    filas: &[Vec<Option<String>>],
    campos: &[CampoAdicional],
    dms_de: &BTreeMap<String, String>,
) -> Veredicto {
    nulos_de(filas, &DIMENSIONES, campos, "Inventario Autos", dms_de)
}

/// La misma calificación para otro cubo de inventario: `dimensiones` son las que vienen en las columnas de cada fila
/// (después del servidor y antes de la existencia; puede no haber ninguna) y `cubo` es el nombre del motivo.
pub fn nulos_de(
    filas: &[Vec<Option<String>>],
    dimensiones: &[(&str, &str)],
    campos: &[CampoAdicional],
    cubo: &str,
    dms_de: &BTreeMap<String, String>,
) -> Veredicto {
    nulos_de_con_regla(
        filas,
        dimensiones,
        campos,
        cubo,
        dms_de,
        &|_, valor| problema(valor),
        TEXTOS_DE_NULOS,
    )
}

/// Igual que [`nulos_de`], pero con la regla de qué valor falla: `problema_de(nombre del campo, valor)` devuelve el valor
/// que incumple o `None` si cumple. `textos` son las frases de las notas: (lo que falla, lo que no tiene el que cumple).
/// Objetivos la usa para su Homologación (todo o nada por servidor).
pub fn nulos_de_con_regla(
    filas: &[Vec<Option<String>>],
    dimensiones: &[(&str, &str)],
    campos: &[CampoAdicional],
    cubo: &str,
    dms_de: &BTreeMap<String, String>,
    problema_de: &dyn Fn(&str, Option<&str>) -> Option<String>,
    textos: (&str, &str),
) -> Veredicto {
    if filas.is_empty() && campos.iter().all(|campo| campo.filas.is_empty()) {
        return Veredicto {
            calificacion: 0.0,
            dms: Vec::new(),
            motivo: format!("Sin filas de {cubo} con existencia en el periodo."),
        };
    }

    let mut por_servidor: BTreeMap<String, Vec<&Vec<Option<String>>>> = BTreeMap::new();
    for fila in filas {
        let servidor = fila.first().cloned().flatten().unwrap_or_else(|| SIN_SERVIDOR.to_string());
        por_servidor.entry(servidor).or_default().push(fila);
    }

    // Los valores de cada campo adicional, agrupados por servidor.
    let campos_por_servidor: Vec<BTreeMap<String, Vec<&FilaDeCampo>>> = campos
        .iter()
        .map(|campo| {
            let mut del_campo: BTreeMap<String, Vec<&FilaDeCampo>> = BTreeMap::new();
            for fila in &campo.filas {
                let servidor = fila.servidor.clone().unwrap_or_else(|| SIN_SERVIDOR.to_string());
                del_campo.entry(servidor).or_default().push(fila);
            }
            del_campo
        })
        .collect();
    // Un servidor que solo aparece en un campo adicional también se evalúa.
    for del_campo in &campos_por_servidor {
        for servidor in del_campo.keys() {
            por_servidor.entry(servidor.clone()).or_default();
        }
    }

    // Columnas: servidor, una por dimensión, y al final la existencia.
    let columna_unidades = dimensiones.len() + 1;
    let mut por_dms: BTreeMap<String, Vec<ServidorNulls>> = BTreeMap::new();
    for (servidor, filas_del_servidor) in por_servidor {
        let filas_evaluadas = filas_del_servidor.len() as i64;
        let mut items: Vec<ItemDeHomologacion> = dimensiones
            .iter()
            .enumerate()
            .map(|(posicion, (_, nombre))| {
                let problemas: Vec<Hallazgo> = filas_del_servidor
                    .iter()
                    .filter_map(|fila| {
                        let valor = problema_de(nombre, celda(fila, posicion + 1))?;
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
        for (campo, del_campo) in campos.iter().zip(&campos_por_servidor) {
            let del_servidor: &[&FilaDeCampo] = del_campo.get(&servidor).map(Vec::as_slice).unwrap_or(&[]);
            let problemas: Vec<Hallazgo> = del_servidor
                .iter()
                .filter_map(|fila| {
                    let valor = problema_de(&campo.nombre, fila.valor.as_deref())?;
                    let unidades = (fila.unidades.abs() > 1e-9).then_some(fila.unidades);
                    Some(Hallazgo { valor, contexto: String::new(), unidades })
                })
                .collect();
            items.push(ItemDeHomologacion::desde_problemas(&campo.nombre, &problemas, del_servidor.len() as i64));
        }

        // Sin dimensiones combinadas (Inventario Refacciones), las filas del servidor son las de su campo más leído.
        let filas_evaluadas = if dimensiones.is_empty() {
            items.iter().filter_map(|item| item.filas_evaluadas).max().unwrap_or(0)
        } else {
            filas_evaluadas
        };
        let cumplen = items.iter().filter(|item| item.cumple).count();
        let calificacion = if cumplen == items.len() { CALIFICACION_MAXIMA } else { CALIFICACION_CON_FALLA };
        let nota = nota_del_servidor(&servidor, calificacion, &items, textos);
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
    let (falla, sin_falla) = textos;
    let motivo = if con_falla == 0 {
        format!(
            "Los {total} servidores no tienen {sin_falla} en las {} dimensiones.",
            dimensiones.len() + campos.len()
        )
    } else {
        format!("{con_falla} de {total} servidores tienen {falla}.")
    };

    Veredicto {
        calificacion,
        dms,
        motivo,
    }
}

/// Agrega a `campos` un valor que leyó otro criterio del cubo, para sumarlo después a Nulls con [`sumar_campos`].
/// `unidades` en 0 significa que esa lectura no las trae.
pub fn anotar(campos: &mut Vec<CampoAdicional>, nombre: &str, servidor: Option<&str>, valor: Option<&str>, unidades: f64) {
    let fila = FilaDeCampo {
        servidor: servidor.filter(|texto| !texto.is_empty()).map(str::to_string),
        valor: valor.map(str::to_string),
        unidades,
    };
    match campos.iter_mut().find(|campo| campo.nombre == nombre) {
        Some(campo) => campo.filas.push(fila),
        None => campos.push(CampoAdicional { nombre: nombre.to_string(), filas: vec![fila] }),
    }
}

/// Suma a un veredicto de Nulls ya calculado lo que leyeron los demás criterios del cubo (`otros`). Nulls abarca todo lo que
/// se usa en la evaluación: lo que otro criterio ve como nulo, vacío, «NULL» o `*NA` también lo baja, aunque Nulls no haya
/// leído ese campo o esa fila (Formato de datos lee también las filas sin existencia). Un campo que Nulls ya marcaba en el
/// servidor se queda con sus filas y unidades, para no contar dos veces. `textos` son los de [`nulos_de_con_regla`].
pub fn sumar_campos(
    veredicto: &mut Veredicto,
    otros: &[CampoAdicional],
    dms_de: &BTreeMap<String, String>,
    textos: (&str, &str),
) {
    if otros.iter().all(|campo| campo.filas.is_empty()) {
        return;
    }
    // servidor → (DMS, resultado), para rearmar los DMS al final.
    let mut servidores: BTreeMap<String, (String, ServidorNulls)> = BTreeMap::new();
    for dms in &veredicto.dms {
        for servidor in &dms.servidores {
            servidores.insert(servidor.servidor.clone(), (dms.dms.clone(), servidor.clone()));
        }
    }

    for campo in otros {
        let mut por_servidor: BTreeMap<String, Vec<&FilaDeCampo>> = BTreeMap::new();
        for fila in &campo.filas {
            let servidor = fila.servidor.clone().unwrap_or_else(|| SIN_SERVIDOR.to_string());
            por_servidor.entry(servidor).or_default().push(fila);
        }
        for (servidor, filas) in por_servidor {
            let problemas: Vec<Hallazgo> = filas
                .iter()
                .filter_map(|fila| {
                    let valor = problema(fila.valor.as_deref())?;
                    let unidades = (fila.unidades.abs() > 1e-9).then_some(fila.unidades);
                    Some(Hallazgo { valor, contexto: String::new(), unidades })
                })
                .collect();
            let mut item = ItemDeHomologacion::desde_problemas(&campo.nombre, &problemas, filas.len() as i64);
            // Un servidor que solo vio otro criterio entra únicamente si tiene algo que reportar.
            if !servidores.contains_key(&servidor) {
                if item.cumple {
                    continue;
                }
                let nuevo = ServidorNulls {
                    servidor: servidor.clone(),
                    calificacion: CALIFICACION_MAXIMA,
                    items: Vec::new(),
                    nota: String::new(),
                    filas_evaluadas: filas.len() as i64,
                };
                servidores.insert(servidor.clone(), (dms_de_servidor(dms_de, &servidor), nuevo));
            }
            let Some((_, resultado)) = servidores.get_mut(&servidor) else { continue };
            let buscado = normalizar(&campo.nombre);
            match resultado.items.iter_mut().find(|existente| normalizar(&existente.dimension) == buscado) {
                Some(existente) => {
                    if existente.cumple && !item.cumple {
                        item.filas_evaluadas = item.filas_evaluadas.max(existente.filas_evaluadas);
                        *existente = item;
                    }
                }
                None => resultado.items.push(item),
            }
        }
    }
    if servidores.is_empty() {
        return;
    }

    let total = servidores.len();
    let mut con_falla = 0;
    let mut dimensiones = 0;
    let mut por_dms: BTreeMap<String, Vec<ServidorNulls>> = BTreeMap::new();
    for (_, (dms, mut servidor)) in servidores {
        let cumple = servidor.items.iter().all(|item| item.cumple);
        servidor.calificacion = if cumple { CALIFICACION_MAXIMA } else { CALIFICACION_CON_FALLA };
        servidor.nota = nota_del_servidor(&servidor.servidor, servidor.calificacion, &servidor.items, textos);
        con_falla += usize::from(!cumple);
        dimensiones = dimensiones.max(servidor.items.len());
        por_dms.entry(dms).or_default().push(servidor);
    }
    veredicto.dms = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let calificaciones: Vec<f64> = servidores.iter().map(|s| s.calificacion).collect();
            DmsNulls { dms: nombre, calificacion: promedio(&calificaciones), servidores }
        })
        .collect();
    let calificaciones_de_dms: Vec<f64> = veredicto.dms.iter().map(|d| d.calificacion).collect();
    veredicto.calificacion = promedio(&calificaciones_de_dms);
    let (falla, sin_falla) = textos;
    veredicto.motivo = if con_falla == 0 {
        format!("Los {total} servidores no tienen {sin_falla} en las {dimensiones} dimensiones.")
    } else {
        format!("{con_falla} de {total} servidores tienen {falla}.")
    };
}

/// Los textos de las notas cuando solo fallan nulos, `*NA` y vacíos.
pub const TEXTOS_DE_NULOS: (&str, &str) = ("nulos, *NA o vacíos", "nulos, *NA ni vacíos");

/// DMS de un servidor, comparando nombres sin mayúsculas, acentos ni signos.
pub fn dms_de_servidor(dms_de: &BTreeMap<String, String>, servidor: &str) -> String {
    let buscado = normalizar(servidor);
    dms_de
        .iter()
        .find(|(nombre, _)| normalizar(nombre) == buscado)
        .map(|(_, dms)| dms.clone())
        .unwrap_or_else(|| SIN_DMS.to_string())
}

/// Nota del servidor: qué dimensión falla, con qué valor y en cuántas filas.
fn nota_del_servidor(servidor: &str, calificacion: f64, items: &[ItemDeHomologacion], textos: (&str, &str)) -> String {
    let (falla, sin_falla) = textos;
    let detalle = detalle_de_dimensiones(items);
    if detalle.is_empty() {
        format!(
            "El servidor {servidor} sacó {calificacion:.2}: ninguna de sus {} dimensiones tiene {sin_falla}.",
            items.len()
        )
    } else {
        format!("El servidor {servidor} sacó {calificacion:.2} porque tiene {falla} en: {detalle}.")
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

    /// Una fila con las seis dimensiones propias bien llenas y existencia 1.
    fn fila_completa(servidor: &str) -> Vec<Option<String>> {
        ["Compañía", "Sucursal", "Sedan", "Versión", "AUTOS NUEVOS", "Marca", "1"]
            .iter()
            .map(|valor| Some(valor.to_string()))
            .fold(vec![Some(servidor.to_string())], |mut fila, valor| {
                fila.push(valor);
                fila
            })
    }

    fn campo(nombre: &str, servidor: &str, valor: Option<&str>) -> CampoAdicional {
        CampoAdicional {
            nombre: nombre.to_string(),
            filas: vec![FilaDeCampo {
                servidor: Some(servidor.to_string()),
                valor: valor.map(str::to_string),
                unidades: 1.0,
            }],
        }
    }

    fn dms() -> BTreeMap<String, String> {
        BTreeMap::from([("EuroFrance".to_string(), "TXT".to_string())])
    }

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

    #[test]
    fn un_asterisco_na_en_un_campo_de_fecha_baja_al_servidor_aunque_las_seis_dimensiones_esten_bien() {
        let filas = vec![fila_completa("EuroFrance")];
        let veredicto = nulos(&filas, &[campo("Fecha Demo", "EuroFrance", Some("*NA"))], &dms());

        let servidor = &veredicto.dms[0].servidores[0];
        assert_eq!(servidor.calificacion, CALIFICACION_CON_FALLA);
        let item = servidor.items.iter().find(|item| item.dimension == "Fecha Demo").expect("el campo es un ítem");
        assert!(!item.cumple);
        assert_eq!(item.filas_con_na, 1);
        assert!(servidor.nota.contains("Fecha Demo"), "la nota dice qué campo falló: {}", servidor.nota);
        assert_eq!(veredicto.calificacion, CALIFICACION_CON_FALLA);
    }

    #[test]
    fn lo_que_detecta_otro_criterio_baja_nulls_aunque_la_fila_no_tenga_existencia() {
        let filas = vec![fila_completa("EuroFrance")];
        let mut veredicto = nulos(&filas, &[campo("Fecha Ult Venta", "EuroFrance", Some("2026-12-01"))], &dms());
        assert_eq!(veredicto.calificacion, CALIFICACION_MAXIMA);

        let mut otros = Vec::new();
        anotar(&mut otros, "Fecha Ult Venta", Some("EuroFrance"), Some("*NA"), 0.0);
        anotar(&mut otros, "Fecha Ult Compra", Some("EuroFrance"), Some("2026-12-02"), 0.0);
        sumar_campos(&mut veredicto, &otros, &dms(), TEXTOS_DE_NULOS);

        let servidor = &veredicto.dms[0].servidores[0];
        assert_eq!(servidor.calificacion, CALIFICACION_CON_FALLA);
        assert_eq!(veredicto.calificacion, CALIFICACION_CON_FALLA);
        let item = servidor.items.iter().find(|item| item.dimension == "Fecha Ult Venta").expect("sigue el campo");
        assert_eq!((item.cumple, item.filas_con_na), (false, 1));
        assert_eq!(item.ejemplos, vec!["«*NA»".to_string()], "sin unidades: no se inventan");
        assert_eq!(servidor.items.len(), DIMENSIONES.len() + 2, "no se duplica el campo que ya revisaba");
        assert!(servidor.nota.contains("Fecha Ult Venta"), "{}", servidor.nota);
    }

    #[test]
    fn un_campo_que_nulls_ya_marcaba_no_se_cuenta_dos_veces() {
        let filas = vec![fila_completa("EuroFrance")];
        let mut veredicto = nulos(&filas, &[campo("Fecha Demo", "EuroFrance", Some("*NA"))], &dms());
        let mut otros = Vec::new();
        anotar(&mut otros, "Fecha Demo", Some("EuroFrance"), Some("*NA"), 0.0);
        anotar(&mut otros, "Fecha Demo", Some("EuroFrance"), Some("*NA"), 0.0);
        sumar_campos(&mut veredicto, &otros, &dms(), TEXTOS_DE_NULOS);

        let item = veredicto.dms[0].servidores[0].items.iter().find(|item| item.dimension == "Fecha Demo").unwrap();
        assert_eq!(item.filas_con_na, 1);
    }

    #[test]
    fn un_campo_con_fecha_valida_deja_al_servidor_en_diez() {
        let filas = vec![fila_completa("EuroFrance")];
        let veredicto = nulos(&filas, &[campo("Fecha Demo", "EuroFrance", Some("2026-12-01"))], &dms());

        let servidor = &veredicto.dms[0].servidores[0];
        assert_eq!(servidor.calificacion, CALIFICACION_MAXIMA);
        assert_eq!(servidor.items.len(), DIMENSIONES.len() + 1);
        assert!(veredicto.motivo.contains("7 dimensiones"), "{}", veredicto.motivo);
    }

    #[test]
    fn un_vin_nulo_o_vacio_tambien_baja_al_servidor() {
        let filas = vec![fila_completa("EuroFrance")];
        let veredicto = nulos(&filas, &[campo("VIN", "EuroFrance", None)], &dms());

        assert_eq!(veredicto.dms[0].servidores[0].calificacion, CALIFICACION_CON_FALLA);
    }

    #[test]
    fn el_campo_de_otro_servidor_no_baja_al_servidor_que_esta_bien() {
        let filas = vec![fila_completa("EuroFrance"), fila_completa("Otro")];
        let veredicto = nulos(&filas, &[campo("Fecha Demo", "Otro", Some("*NA"))], &dms());

        let por_servidor: BTreeMap<&str, f64> = veredicto
            .dms
            .iter()
            .flat_map(|dms| dms.servidores.iter())
            .map(|servidor| (servidor.servidor.as_str(), servidor.calificacion))
            .collect();
        assert_eq!(por_servidor["EuroFrance"], CALIFICACION_MAXIMA);
        assert_eq!(por_servidor["Otro"], CALIFICACION_CON_FALLA);
    }
}
