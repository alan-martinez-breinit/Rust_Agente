//! Reglas de **Objetivos Autos y Objetivos Servicio**: los dos cubos se evalúan igual.
//!
//! El periodo (del día 1 del mes de ayer hasta ayer) se lee una vez, con todas las dimensiones del cubo, y se guarda en la
//! BD temporal. De ahí salen los cuatro criterios:
//! - **Información actualizada:** la FechaFinOP de cada servidor (la califica `inventario_autos::informacion_actualizada`).
//! - **Homologación:** Compañía, Sucursal, Marca Sucursal, Nuevo / Usado y Tipo de venta sin «NA».
//! - **Nulls o *NA:** ninguna dimensión con NULL, vacío, espacios en blanco, «NULL» ni `*NA`.
//! - **Formato de datos:** los campos de fecha en AAAA-MM-DD (o 1900-01-01).
//!
//! Cada servidor vale 10 o 5 y la calificación de cada criterio es el promedio de sus servidores
//! (`salida::promediar_por_servidor`). «Información duplicada» no aplica. Se revisan todas las filas de la consulta, también
//! las de meta en 0.
//!
//! No entran las dimensiones del calendario de Artus (Día, Mes, Año, Semana…): no son datos del cliente, `dia` llega como
//! AAAA/MM/DD, y los Calendarios y Mes GM pueden no traer valores (juntarlos dejaría la consulta sin filas).

use std::collections::BTreeMap;

use chrono::{Datelike, NaiveDate};
use reqwest::Client;

use crate::calendario::{formato_dia, leer_fecha};
use crate::inventario_autos::nulos::{CampoAdicional, FilaDeCampo, nulos_de, nulos_de_con_regla};
use crate::lectura::Fila;
use crate::salida::{CriterioDelArchivo, DmsDelArchivo, servidor_sin_registros};
use crate::venta_autos::formato_datos::{self, Campo, Observacion, formato_de_datos_con};
use crate::venta_autos::homologacion::es_na;
use crate::venta_autos::nulls_na_vacios::Veredicto;

pub const REGLA_DE_INFORMACION: &str = "Se usa FechaFinOP de cada servidor. 10 si es la de hoy. Si es la del día hábil anterior: 10 si el servidor corre antes de medianoche y 5 si corre después o no hay dato de su horario. Cualquier otra fecha: 5. El horario sale de «Cargas de noche» del backend (cuenta el tramo con más ejecuciones). La calificación es el promedio de los servidores; uno sin FechaFinOP no se evalúa y no cuenta.";
pub const REGLA_DE_HOMOLOGACION: &str = "Por servidor, Compañía, Sucursal, Marca Sucursal, Nuevo / Usado y Tipo de venta (las que traiga el cubo) no deben tener ningún «NA». El servidor vale 10 si todo cumple y 5 si algo falla. La calificación es el promedio de los servidores.";
pub const REGLA_DE_NULOS: &str = "Por servidor, ninguna dimensión del cubo (menos las del calendario) debe tener NULL, vacíos, espacios en blanco, «NULL» ni *NA. El servidor vale 10 si todo cumple y 5 si algo falla. La calificación es el promedio de los servidores.";
pub const REGLA_DE_FORMATO: &str = "Por servidor, los campos de fecha deben venir como AAAA-MM-DD o 1900-01-01 en todos sus registros. El servidor vale 10 si todos cumplen y 5 si alguno no. La calificación es el promedio de los servidores.";

/// Dimensiones del calendario de Artus: no se revisan.
const DIMENSIONES_DE_CALENDARIO: [&str; 10] = [
    "dia",
    "mes",
    "ano",
    "nombre-mes",
    "nombre-largo-mes",
    "calendario-4-4-5",
    "calendario-5-4-4",
    "semana",
    "trimestre",
    "mes-gm",
];

/// Las de Homologación, con su nombre canónico (`artus::slug_en_cubo` lo traduce al de cada cliente). Objetivos Servicio
/// llama `tipo-venta-serv-most` al Tipo de venta.
const DIMENSIONES_DE_HOMOLOGACION: [&str; 6] =
    ["companias", "sucursal", "marca-sucursal", "nuevousado", "tipo-de-venta", "tipo-venta-serv-most"];

/// Una dimensión leída de la consulta del periodo, con sus valores por servidor.
#[derive(Debug, Clone)]
pub struct Dimension {
    pub slug: String,
    pub campo: CampoAdicional,
}

/// Las dimensiones que se revisan: todas las del cubo menos el servidor y las del calendario, en el orden del esquema.
/// Cada una es (slug, nombre).
pub fn dimensiones_a_revisar(nombres: &[(String, String)], dimension_de_servidor: &str) -> Vec<(String, String)> {
    nombres
        .iter()
        .filter(|(slug, _)| slug != dimension_de_servidor && !DIMENSIONES_DE_CALENDARIO.contains(&slug.as_str()))
        .cloned()
        .collect()
}

pub fn es_de_homologacion(slug: &str) -> bool {
    DIMENSIONES_DE_HOMOLOGACION.iter().any(|canonico| crate::artus::slug_en_cubo(canonico) == slug)
}

/// `true` si el slug o el nombre dicen que es una fecha («Fecha…» o «Fec_…»).
pub fn es_de_fecha(slug: &str, nombre: &str) -> bool {
    let nombre = nombre.to_lowercase();
    nombre.contains("fecha") || nombre.starts_with("fec_") || slug.starts_with("fec-")
}

/// Los servidores a los que la consulta con todas las dimensiones les trae menos que la de solo servidor. Artus no
/// devuelve la fila que no tiene valor en alguna de las dimensiones pedidas, así que calificar esa lectura sería calificar
/// de menos (a CAJEME «Mes GM» le vaciaba la consulta y quedaba en 0).
pub fn servidores_con_filas_perdidas(solo_servidor: &[Fila], ancha: &[Fila]) -> Vec<String> {
    let totales = |filas: &[Fila]| {
        let mut por_servidor: BTreeMap<String, f64> = BTreeMap::new();
        for fila in filas {
            let servidor = fila.valores.first().cloned().flatten().unwrap_or_default();
            *por_servidor.entry(servidor).or_default() += fila.unidades;
        }
        por_servidor
    };
    let en_la_ancha = totales(ancha);
    totales(solo_servidor)
        .into_iter()
        .filter(|(servidor, total)| {
            // Margen para el redondeo al sumar importes.
            en_la_ancha.get(servidor).is_none_or(|suma| (suma - total).abs() > (total.abs() * 0.0001).max(0.5))
        })
        .map(|(servidor, _)| servidor)
        .collect()
}

/// Lee un campo de la consulta del periodo: servidor y `slug`, con todas sus filas. Devuelve también si quedó completa.
#[allow(clippy::too_many_arguments)]
pub async fn leer_dimension(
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
) -> Result<(Dimension, bool), String> {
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
    let filas = lectura
        .filas
        .into_iter()
        .map(|fila| FilaDeCampo {
            servidor: fila.valores.first().cloned().flatten(),
            valor: fila.valores.get(1).cloned().flatten(),
            // El indicador de estos cubos es una meta (unidades o dinero): no se cita en las notas.
            unidades: 0.0,
        })
        .collect();
    let dimension = Dimension { slug: slug.to_string(), campo: CampoAdicional { nombre: nombre.to_string(), filas } };
    Ok((dimension, lectura.completa))
}

/// Homologación: las dimensiones de [`es_de_homologacion`] sin ningún «NA».
pub fn homologacion(cubo: &str, dimensiones: &[Dimension], dms_de: &BTreeMap<String, String>) -> Veredicto {
    let campos: Vec<CampoAdicional> =
        dimensiones.iter().filter(|d| es_de_homologacion(&d.slug)).map(|d| d.campo.clone()).collect();
    let veredicto = nulos_de_con_regla(
        &[],
        &[],
        &campos,
        cubo,
        dms_de,
        &|_, valor| es_na(valor).then(|| valor.unwrap_or_default().trim().to_string()),
        ("«NA»", "«NA»"),
    );
    con_motivo_sin_filas(veredicto, cubo)
}

/// Nulls o *NA: todas las dimensiones leídas.
pub fn nulos(cubo: &str, dimensiones: &[Dimension], dms_de: &BTreeMap<String, String>) -> Veredicto {
    let campos: Vec<CampoAdicional> = dimensiones.iter().map(|d| d.campo.clone()).collect();
    con_motivo_sin_filas(nulos_de(&[], &[], &campos, cubo, dms_de), cubo)
}

/// Formato de datos: las dimensiones de fecha.
pub fn formato(cubo: &str, dimensiones: &[Dimension], dms_de: &BTreeMap<String, String>) -> formato_datos::Veredicto {
    let mut observaciones = Vec::new();
    for dimension in dimensiones.iter().filter(|d| es_de_fecha(&d.slug, &d.campo.nombre)) {
        let campo = Campo { slug: dimension.slug.clone(), nombre: nombre_de_fecha(&dimension.campo.nombre) };
        for fila in &dimension.campo.filas {
            observaciones.push(Observacion {
                servidor: fila.servidor.clone().unwrap_or_default(),
                campo: campo.clone(),
                valor: fila.valor.clone(),
            });
        }
    }
    formato_de_datos_con(&observaciones, dms_de, cubo, &|_| false)
}

/// «Fec_finOP» se muestra como «FechaFinOP» (así además la reconoce la regla de fechas compartida, que busca «FECHA»).
fn nombre_de_fecha(nombre: &str) -> String {
    if nombre.to_lowercase().contains("fecha") {
        return nombre.to_string();
    }
    let resto = match nombre.get(..4) {
        Some(prefijo) if prefijo.eq_ignore_ascii_case("fec_") => &nombre[4..],
        _ => return format!("Fecha {nombre}"),
    };
    let mut letras = resto.chars();
    match letras.next() {
        Some(primera) => format!("Fecha{}{}", primera.to_uppercase(), letras.as_str()),
        None => "Fecha".to_string(),
    }
}

/// Sin filas, el texto compartido habla de «existencia», que estos cubos no tienen.
fn con_motivo_sin_filas(mut veredicto: Veredicto, cubo: &str) -> Veredicto {
    if veredicto.dms.is_empty() {
        veredicto.motivo = format!("Sin filas de {cubo} en el periodo.");
    }
    veredicto
}

const MESES: [&str; 12] = [
    "enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre",
];

/// «1 al 29 de diciembre de 2026» (el periodo siempre cae en un solo mes).
fn periodo_en_palabras(desde: NaiveDate, hasta: NaiveDate) -> String {
    let fin = format!("{} de {} de {}", hasta.day(), MESES[hasta.month0() as usize], hasta.year());
    if desde == hasta { fin } else { format!("{} al {fin}", desde.day()) }
}

/// Por qué algo quedó sin evaluar, dicho sin tecnicismos.
#[derive(Clone, Copy, PartialEq)]
enum NoEvaluado {
    SinDatos,
    SinConsulta,
    SinFechaDeCarga,
    /// Su fecha de carga es posterior a hoy.
    FechaPosterior(NaiveDate),
    SinFechas,
}

impl NoEvaluado {
    /// La nota del servidor.
    fn nota(self, servidor: &str, cubo: &str, periodo: &str) -> String {
        match self {
            Self::SinDatos => format!("No se evaluó: {servidor} no tiene datos de {cubo} del {periodo}."),
            Self::SinConsulta => format!("No se evaluó: no se pudo consultar la información de {servidor}."),
            Self::SinFechaDeCarga => format!(
                "No se evaluó: los datos de {servidor} no traen la fecha de carga (FechaFinOP), así que no se puede saber si está al día."
            ),
            Self::FechaPosterior(fecha) => format!(
                "No se evaluó: la fecha de carga de {servidor} es {}, posterior a hoy, así que no se puede saber si está al día.",
                formato_dia(fecha)
            ),
            Self::SinFechas => format!("No se evaluó: los datos de {servidor} no traen ninguna fecha que revisar."),
        }
    }

    /// Lo mismo en corto, para juntar a los servidores en el resumen del criterio.
    fn en_corto(self, periodo: &str) -> String {
        match self {
            Self::SinDatos => format!("sin datos del {periodo}"),
            Self::SinConsulta => "no se pudo consultar su información".to_string(),
            Self::SinFechaDeCarga => "sus datos no traen la fecha de carga".to_string(),
            Self::FechaPosterior(fecha) => format!("su fecha de carga, {}, es posterior a hoy", formato_dia(fecha)),
            Self::SinFechas => "sus datos no traen fechas que revisar".to_string(),
        }
    }
}

/// La fecha de carga más lejana de cada servidor que sea posterior a hoy. Esas fechas no cuentan, y la nota de quien solo
/// trae de esas tiene que decirlo (no que le falta la fecha).
pub fn fechas_posteriores(filas: &[FilaDeCampo], hoy: NaiveDate) -> BTreeMap<String, NaiveDate> {
    let mut posteriores: BTreeMap<String, NaiveDate> = BTreeMap::new();
    for fila in filas {
        let Some(fecha) = fila.valor.as_deref().and_then(leer_fecha).filter(|fecha| *fecha > hoy) else {
            continue;
        };
        let servidor = fila.servidor.clone().unwrap_or_default();
        let guardada = posteriores.entry(servidor).or_insert(fecha);
        *guardada = (*guardada).max(fecha);
    }
    posteriores
}

/// Deja en las notas, con palabras sencillas, por qué no se evaluó lo que quedó sin calificación: cada servidor lleva su
/// motivo y el resumen del criterio los nombra. Cuando un criterio no pudo evaluar a nadie (no hay datos, o no traen lo
/// que revisa) también se listan los servidores. «Información duplicada» se queda con su «No aplica».
pub fn explicar_lo_no_evaluado(
    criterios: &mut [CriterioDelArchivo],
    cubo: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
    universo: &BTreeMap<String, Vec<String>>,
    posteriores: &BTreeMap<String, NaiveDate>,
    lectura_completa: bool,
) {
    let periodo = periodo_en_palabras(desde, hasta);
    // Qué servidores hay y cuáles trajeron datos: lo dice Nulls, que lee todas las dimensiones. Si nadie trajo, son los del
    // backend. Cada uno es (DMS, [(servidor, tiene datos)]).
    let plantilla: Vec<(String, Vec<(String, bool)>)> =
        match criterios.iter().find(|c| c.criterio.starts_with("Nulls") && !c.dms.is_empty()) {
            Some(nulos) => nulos
                .dms
                .iter()
                .map(|d| {
                    let servidores = d.servidores.iter().map(|s| (s.servidor.clone(), s.sin_registros != Some(true)));
                    (d.dms.clone(), servidores.collect())
                })
                .collect(),
            None => universo
                .iter()
                .map(|(dms, servidores)| (dms.clone(), servidores.iter().map(|s| (s.clone(), false)).collect()))
                .collect(),
        };
    let sin_datos = if lectura_completa { NoEvaluado::SinDatos } else { NoEvaluado::SinConsulta };

    for criterio in criterios.iter_mut().filter(|c| c.criterio != "Información duplicada") {
        // Lo que le falta a un servidor que sí trae datos.
        let con_datos_pero = match criterio.criterio.as_str() {
            "Información actualizada" => NoEvaluado::SinFechaDeCarga,
            "Formato de datos" => NoEvaluado::SinFechas,
            _ => sin_datos,
        };
        if criterio.dms.is_empty() {
            criterio.dms = plantilla
                .iter()
                .map(|(dms, servidores)| DmsDelArchivo {
                    dms: dms.clone(),
                    calificacion: None,
                    servidores: servidores
                        .iter()
                        .map(|(nombre, tiene_datos)| {
                            let mut servidor = servidor_sin_registros(nombre);
                            if *tiene_datos {
                                servidor.sin_registros = None;
                            }
                            servidor
                        })
                        .collect(),
                })
                .collect();
        }

        let mut grupos: Vec<(NoEvaluado, Vec<String>)> = Vec::new();
        let mut alguien_evaluado = false;
        for servidor in criterio.dms.iter_mut().flat_map(|d| d.servidores.iter_mut()) {
            if servidor.calificacion.is_some() {
                alguien_evaluado = true;
                continue;
            }
            let razon = match posteriores.get(&servidor.servidor) {
                _ if servidor.sin_registros == Some(true) => sin_datos,
                Some(fecha) if con_datos_pero == NoEvaluado::SinFechaDeCarga => NoEvaluado::FechaPosterior(*fecha),
                _ => con_datos_pero,
            };
            servidor.nota = Some(razon.nota(&servidor.servidor, cubo, &periodo));
            match grupos.iter_mut().find(|(otra, _)| *otra == razon) {
                Some((_, nombres)) => nombres.push(servidor.servidor.clone()),
                None => grupos.push((razon, vec![servidor.servidor.clone()])),
            }
        }
        let lista = grupos
            .iter()
            .map(|(razon, nombres)| format!("{} ({})", nombres.join(", "), razon.en_corto(&periodo)))
            .collect::<Vec<_>>()
            .join("; ");

        if !alguien_evaluado {
            // Sin nadie que calificar no hay calificación (con servidores en la lista, el piso de 5 le pondría una).
            criterio.calificacion = None;
            criterio.motivo = if lista.is_empty() {
                format!("No se evaluó: {cubo} no tiene datos del {periodo}.")
            } else {
                format!("No se evaluó ningún servidor. Sin evaluar: {lista}.")
            };
        } else if !lista.is_empty() {
            criterio.motivo.push_str(&format!(" Sin evaluar: {lista}."));
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn dimension(slug: &str, nombre: &str, valores: &[(&str, Option<&str>)]) -> Dimension {
        Dimension {
            slug: slug.to_string(),
            campo: CampoAdicional {
                nombre: nombre.to_string(),
                filas: valores
                    .iter()
                    .map(|(servidor, valor)| FilaDeCampo {
                        servidor: Some(servidor.to_string()),
                        valor: valor.map(str::to_string),
                        unidades: 0.0,
                    })
                    .collect(),
            },
        }
    }

    fn dms() -> BTreeMap<String, String> {
        BTreeMap::from([("A".to_string(), "BPRO".to_string()), ("B".to_string(), "BPRO".to_string())])
    }

    fn notas(veredicto: &Veredicto) -> Vec<f64> {
        veredicto.dms.iter().flat_map(|d| d.servidores.iter().map(|s| s.calificacion)).collect()
    }

    #[test]
    fn se_revisan_todas_menos_el_servidor_y_el_calendario() {
        let par = |slug: &str| (slug.to_string(), slug.to_string());
        let nombres =
            vec![par("dia"), par("mes"), par("semana"), par("servidor"), par("sucursal"), par("vendedor"), par("fec-finop")];
        let slugs: Vec<String> = dimensiones_a_revisar(&nombres, "servidor").into_iter().map(|(slug, _)| slug).collect();
        assert_eq!(slugs, vec!["sucursal", "vendedor", "fec-finop"]);
    }

    #[test]
    fn homologacion_solo_mira_sus_dimensiones_y_el_na() {
        let dimensiones = vec![
            dimension("sucursal", "Sucursal", &[("A", Some("Matriz")), ("B", Some("NA"))]),
            // El *NA y lo vacío son de Nulls; el Vendedor no es de Homologación.
            dimension("marca-sucursal", "Marca Sucursal", &[("A", Some("*NA")), ("B", Some("  "))]),
            dimension("vendedor", "Vendedor", &[("A", Some("NA")), ("B", Some("Juan"))]),
        ];
        let veredicto = homologacion("Objetivos Autos", &dimensiones, &dms());
        assert_eq!(notas(&veredicto), vec![10.0, 5.0]);
        let b = &veredicto.dms[0].servidores[1];
        assert!(b.nota.contains("«NA» en: Sucursal"), "{}", b.nota);
        assert!(!b.nota.contains("unidades"), "{}", b.nota);
    }

    #[test]
    fn nulls_mira_todas_las_dimensiones_y_recorta_los_espacios() {
        for malo in [None, Some(""), Some("   "), Some(" *NA "), Some("null")] {
            let dimensiones = vec![dimension("vendedor", "Vendedor", &[("A", Some("Juan")), ("B", malo)])];
            assert_eq!(notas(&nulos("Objetivos Autos", &dimensiones, &dms())), vec![10.0, 5.0], "{malo:?}");
        }
        // El «NA» sin asterisco es de Homologación.
        let dimensiones = vec![dimension("vendedor", "Vendedor", &[("A", Some("NA"))])];
        assert_eq!(notas(&nulos("Objetivos Autos", &dimensiones, &dms())), vec![10.0]);
    }

    #[test]
    fn una_fecha_se_reconoce_por_el_nombre_o_el_slug() {
        assert!(es_de_fecha("fec-finop", "Fec_finOP"));
        assert!(es_de_fecha("fecha-venta", "Fecha Venta"));
        assert!(!es_de_fecha("fuente-venta", "Fuente Venta"));
        assert_eq!(nombre_de_fecha("Fec_iniOP"), "FechaIniOP");
        assert_eq!(nombre_de_fecha("Fecha Venta"), "Fecha Venta");
    }

    #[test]
    fn formato_revisa_solo_las_fechas_y_un_registro_mal_baja_a_cinco() {
        let dimensiones = vec![
            dimension("fec-finop", "Fec_finOP", &[("A", Some("2026-12-30")), ("B", Some("2026/12/30"))]),
            dimension("fec-iniop", "Fec_iniOP", &[("A", Some("1900-01-01")), ("B", Some("2026-12-01"))]),
            dimension("vendedor", "Vendedor", &[("A", Some("*NA"))]),
        ];
        let veredicto = formato("Objetivos Autos", &dimensiones, &dms());
        let servidores = &veredicto.dms[0].servidores;
        assert_eq!((servidores[0].calificacion, servidores[1].calificacion), (10.0, 5.0));
        assert!(servidores[1].nota.contains("«2026/12/30» en FechaFinOP"), "{}", servidores[1].nota);
    }

    #[test]
    fn un_servidor_que_pierde_filas_en_la_consulta_ancha_se_detecta() {
        let fila = |servidor: &str, unidades: f64| Fila { valores: vec![Some(servidor.to_string())], unidades, mas: Vec::new() };
        let solo = [fila("A", 10.0), fila("B", 7.0), fila("C", 0.0)];
        // A cuadra repartido en dos filas; B viene corto y C no viene (aunque su meta sea 0).
        let ancha = [fila("A", 6.0), fila("A", 4.0), fila("B", 5.0)];
        assert_eq!(servidores_con_filas_perdidas(&solo, &ancha), vec!["B", "C"]);
        assert!(servidores_con_filas_perdidas(&solo, &solo).is_empty());
    }

    fn criterio(nombre: &str, servidores: Vec<crate::salida::ServidorDelArchivo>) -> CriterioDelArchivo {
        let mut criterio = crate::salida::criterio_no_aplica(nombre, "", "sin revisar");
        if !servidores.is_empty() {
            criterio.calificacion = Some(10.0);
            criterio.motivo = "Todo bien.".to_string();
            criterio.dms = vec![DmsDelArchivo { dms: "BPRO".to_string(), calificacion: Some(10.0), servidores }];
        }
        criterio
    }

    fn evaluado(nombre: &str) -> crate::salida::ServidorDelArchivo {
        let mut servidor = servidor_sin_registros(nombre);
        servidor.sin_registros = None;
        servidor.calificacion = Some(10.0);
        servidor
    }

    fn periodo() -> (NaiveDate, NaiveDate) {
        (NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(), NaiveDate::from_ymd_opt(2026, 12, 29).unwrap())
    }

    #[test]
    fn cada_servidor_sin_calificar_dice_por_que_en_su_nota_y_en_el_resumen() {
        let mut criterios = vec![
            // El cubo no trae FechaFinOP: nadie se evalúa aunque haya datos.
            criterio("Información actualizada", Vec::new()),
            criterio("Nulls, NA o vacíos", vec![evaluado("Norte"), servidor_sin_registros("Sur")]),
        ];
        let (desde, hasta) = periodo();
        explicar_lo_no_evaluado(&mut criterios, "Objetivos Autos", desde, hasta, &BTreeMap::new(), &BTreeMap::new(), true);

        let actualizada = &criterios[0];
        assert_eq!(actualizada.calificacion, None);
        let notas: Vec<&str> = actualizada.dms[0].servidores.iter().map(|s| s.nota.as_deref().unwrap()).collect();
        assert!(notas[0].contains("los datos de Norte no traen la fecha de carga"), "{}", notas[0]);
        assert_eq!(notas[1], "No se evaluó: Sur no tiene datos de Objetivos Autos del 1 al 29 de diciembre de 2026.");
        assert_eq!(
            actualizada.motivo,
            "No se evaluó ningún servidor. Sin evaluar: Norte (sus datos no traen la fecha de carga); Sur (sin datos del 1 al 29 de diciembre de 2026)."
        );

        let nulos = &criterios[1];
        assert_eq!(nulos.calificacion, Some(10.0));
        assert_eq!(nulos.dms[0].servidores[0].nota, None);
        assert_eq!(nulos.motivo, "Todo bien. Sin evaluar: Sur (sin datos del 1 al 29 de diciembre de 2026).");
    }

    #[test]
    fn sin_datos_de_nadie_se_listan_los_servidores_del_backend_y_no_queda_calificacion() {
        let mut vacio = criterio("Nulls, NA o vacíos", Vec::new());
        vacio.calificacion = Some(0.0);
        let mut criterios = vec![vacio];
        let universo = BTreeMap::from([("BPRO".to_string(), vec!["Norte".to_string()])]);
        let (desde, hasta) = periodo();
        explicar_lo_no_evaluado(&mut criterios, "Objetivos Autos", desde, hasta, &universo, &BTreeMap::new(), true);
        assert_eq!(criterios[0].calificacion, None);
        assert_eq!(criterios[0].dms[0].servidores[0].sin_registros, Some(true));
        assert!(criterios[0].motivo.contains("Sin evaluar: Norte (sin datos del 1 al 29"), "{}", criterios[0].motivo);
    }

    #[test]
    fn una_fecha_posterior_a_hoy_se_dice_como_tal() {
        let hoy = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
        let fila = |valor: &str| FilaDeCampo { servidor: Some("Norte".to_string()), valor: Some(valor.to_string()), unidades: 0.0 };
        let posteriores = fechas_posteriores(&[fila("2026-12-31"), fila("2026-12-29"), fila("")], hoy);
        let mut criterios = vec![
            criterio("Información actualizada", Vec::new()),
            criterio("Nulls, NA o vacíos", vec![evaluado("Norte")]),
        ];
        let (desde, hasta) = periodo();
        explicar_lo_no_evaluado(&mut criterios, "Objetivos Autos", desde, hasta, &BTreeMap::new(), &posteriores, true);
        assert_eq!(
            criterios[0].dms[0].servidores[0].nota.as_deref(),
            Some("No se evaluó: la fecha de carga de Norte es 2026/12/31, posterior a hoy, así que no se puede saber si está al día.")
        );
    }

    #[test]
    fn sin_filas_el_motivo_no_habla_de_existencia() {
        let veredicto = nulos("Objetivos Servicio", &[], &dms());
        assert_eq!(veredicto.motivo, "Sin filas de Objetivos Servicio en el periodo.");
    }
}
