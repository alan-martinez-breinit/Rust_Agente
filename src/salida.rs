//! Salida de la evaluación: un solo JSON por cliente con la forma
//! cliente → cubo → criterios → DMS → servidores → (detalle del criterio).
//! Este módulo solo arma y guarda el JSON; el envío al backend está en `backend::envio_de_evaluaciones`.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use chrono::NaiveDate;
use serde::Serialize;

use crate::calendario::formato_dia;
use crate::venta_autos::homologacion::{ItemDeHomologacion, Veredicto as VeredictoHomologacion};
use crate::venta_autos::informacion_actualizada::Veredicto as VeredictoInformacion;
use crate::venta_autos::informacion_duplicada::{GrupoDuplicado, Veredicto as VeredictoDuplicados};
use crate::venta_autos::informacion_negativa_positiva::{
    CompaniaEvaluada, Veredicto as VeredictoNegativaPositiva,
};

/// Una calificación para mostrar en texto: un 5 exacto se escribe «5», sin decimales; lo demás respeta la precisión que pida
/// el formato (`{:.2}` por omisión).
#[derive(Clone, Copy)]
pub struct Nota(pub f64);

impl std::fmt::Display for Nota {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if (self.0 - 5.0).abs() < 1e-9 {
            return f.write_str("5");
        }
        write!(f, "{:.*}", f.precision().unwrap_or(2), self.0)
    }
}

/// Carpeta de salida, relativa al directorio de trabajo.
const CARPETA_DE_SALIDA: [&str; 2] = ["evaluaciones", "venta autos"];
fn ser_calificacion_opt<S>(v: &Option<f64>, s: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    match v {
        None => s.serialize_none(),
        Some(n) => {
            let n = piso_calificacion(*n);
            ser_calificacion_f64(&n, s)
        }
    }
}

fn ser_calificacion_f64<S>(n: &f64, s: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    let n = *n;
    if (n - n.round()).abs() < 1e-9 {
        s.serialize_i64(n.round() as i64)
    } else {
        s.serialize_f64(((n * 100.0).round()) / 100.0)
    }
}

fn piso_calificacion(n: f64) -> f64 {
    n.max(5.0)
}
fn piso_calificacion_opt(n: Option<f64>) -> Option<f64> {
    n.map(piso_calificacion)
}


#[derive(Serialize)]
pub struct ArchivoDelCliente {
    pub cliente: String,
    /// Cuánto tardó evaluar el cliente: segundos y, entre paréntesis, 00:00:00 (ver [`formato_de_tiempo`]).
    pub tiempo_de_evaluacion: String,
    pub cubo: CuboDelArchivo,
}

/// Tiempo de evaluación para el JSON: los segundos completos y, entre paréntesis, la misma duración como 00:00:00.
/// Ej.: `312 s (00:05:12)`.
pub fn formato_de_tiempo(duracion: std::time::Duration) -> String {
    let total = duracion.as_secs();
    let horas = total / 3600;
    let minutos = (total % 3600) / 60;
    let segundos = total % 60;
    format!("{total} s ({horas:02}:{minutos:02}:{segundos:02})")
}

#[derive(Serialize)]
pub struct CuboDelArchivo {
    pub nombre: String,
    pub dia_evaluado: String,
    pub fecha_esperada: String,
    /// Tiempo total de evaluación del cubo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tiempo_de_evaluacion: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tiempo_ms: Option<u128>,
    pub criterios: Vec<CriterioDelArchivo>,
}

#[derive(Serialize)]
pub struct CriterioDelArchivo {
    pub criterio: String,
    /// `None` (sin nota) si ningún DMS del criterio tiene nota, p. ej. prefijos sin clientes que evaluar.
    #[serde(serialize_with = "ser_calificacion_opt")]
    pub calificacion: Option<f64>,
    pub motivo: String,
    /// La regla que se aplicó, en una frase (p. ej. «Cada dimensión debe tener 0 filas con NA.»).
    pub regla: String,
    /// Tiempo que tardó en evaluarse este criterio (milisegundos).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tiempo_ms: Option<u128>,
    /// Tiempo legible del criterio.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tiempo_de_evaluacion: Option<String>,
    pub dms: Vec<DmsDelArchivo>,
}

#[derive(Serialize)]
pub struct DmsDelArchivo {
    pub dms: String,
    /// `None` si ningún servidor del DMS tiene nota en el criterio.
    #[serde(serialize_with = "ser_calificacion_opt")]
    pub calificacion: Option<f64>,
    pub servidores: Vec<ServidorDelArchivo>,
}

/// Una sucursal de un servidor en «Información actualizada» de Inventario Autos.
#[derive(Serialize)]
pub struct SucursalDelArchivo {
    pub sucursal: String,
    /// La fecha de la sucursal que cuenta (`AAAA/MM/DD`): con FechaFinOP, la de hoy o la del día hábil anterior (no se
    /// manda si no tiene ninguna); con Fecha Entrada Inventario, su última fecha.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ultimo_movimiento: Option<String>,
    /// `true` si llega al día hábil anterior (o después).
    pub al_dia: bool,
}

/// Un servidor. Cada criterio llena solo los campos que le corresponden.
#[derive(Serialize)]
pub struct ServidorDelArchivo {
    pub servidor: String,
    /// `None` si el servidor no tuvo datos para el criterio: no se califica y no cuenta en el promedio del DMS.
    #[serde(serialize_with = "ser_calificacion_opt")]
    pub calificacion: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ultimo_dia: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub al_dia: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<ItemDeHomologacion>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grupos_evaluados: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duplicados: Option<Vec<GrupoDuplicado>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub companias: Option<Vec<CompaniaEvaluada>>,
    /// Servicio y refacciones: grupos compañía-sucursal-folio orden-folio factura con más de 1 orden facturada.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ordenes_duplicadas: Option<Vec<crate::venta_servicio_refacciones::informacion_duplicada::OrdenDuplicada>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub campos: Option<Vec<crate::venta_autos::formato_datos::CampoFormato>>,
    /// Prefijos: cuántos clientes del mes se revisaron en el servidor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clientes_evaluados: Option<usize>,
    /// Prefijos: claves de clientes del mes que no tienen prefijo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claves_sin_prefijo: Option<Vec<String>>,
    /// Prefijos: todas las claves del mes que se evaluaron (con y sin prefijo).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claves_evaluadas: Option<Vec<String>>,
    /// Prefijos: claves que cumplen pero cuyo nombre de cliente es «NA» (mal homologado): se avisan.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claves_con_advertencia: Option<Vec<String>>,
    /// Prefijos: registros con prefijo cuyo cliente es NA (`S15-NA`); no entran en la evaluación.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub registros_na: Option<Vec<String>>,
    /// Inventario Autos: cada sucursal del servidor con su último movimiento y si llega al día hábil anterior.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sucursales: Option<Vec<SucursalDelArchivo>>,
    /// Por qué el servidor sacó esa calificación (la dicen los criterios que la explican por servidor).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nota: Option<String>,
    /// Una línea por cada cosa que no cumplió, con sus cifras (ver `explicacion`). El backend solo la muestra.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explicacion: Option<Vec<String>>,
    /// Lo mismo en una línea corta, para la tabla del DMS; vacío si no hay qué resumir.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resumen: Option<String>,
    /// `true` si el servidor del DMS no tuvo registros para este criterio en el mes: queda sin nota.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sin_registros: Option<bool>,
    /// Filas (o unidades) que se revisaron en el servidor. Ausente si el servidor no tuvo registros;
    /// `null` si no se pudo medir (lectura incompleta).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filas_evaluadas: Option<Option<i64>>,
}

impl ServidorDelArchivo {
    /// Servidor con solo servidor y calificación; cada criterio completa lo suyo.
    fn basico(servidor: &str, calificacion: f64) -> Self {
        Self::con_nota(servidor, Some(calificacion))
    }

    fn con_nota(servidor: &str, calificacion: Option<f64>) -> Self {
        Self {
            servidor: servidor.to_string(),
            calificacion,
            ultimo_dia: None,
            al_dia: None,
            items: None,
            grupos_evaluados: None,
            duplicados: None,
            companias: None,
            ordenes_duplicadas: None,
            campos: None,
            clientes_evaluados: None,
            claves_sin_prefijo: None,
            claves_evaluadas: None,
            claves_con_advertencia: None,
            registros_na: None,
            sucursales: None,
            nota: None,
            explicacion: None,
            resumen: None,
            sin_registros: None,
            filas_evaluadas: None,
        }
    }
}

/// Un servidor del DMS que el criterio no trajo: no tuvo datos (sin registros en el mes, o sin unidades en la ventana de revisión).
/// No es 0 ni atrasado: queda sin nota, así que no baja el promedio del DMS ni del criterio.
pub fn servidor_sin_registros(servidor: &str) -> ServidorDelArchivo {
    ServidorDelArchivo {
        sin_registros: Some(true),
        ..ServidorDelArchivo::con_nota(servidor, None)
    }
}

/// Promedio con dos decimales de las notas que hay. Los servidores o DMS sin nota no cuentan. `None` si no hay ninguna.
fn promedio_de_notas(valores: impl Iterator<Item = Option<f64>>) -> Option<f64> {
    let notas: Vec<f64> = valores.flatten().collect();
    if notas.is_empty() {
        return None;
    }
    Some(((notas.iter().sum::<f64>() / notas.len() as f64) * 100.0).round() / 100.0)
}

/// Los servidores que el agente conoce para cada DMS (`universo`: DMS → servidores) y que un criterio no trajo quedan en ese criterio
/// **sin nota**: no cuentan como 0 ni como atrasados. Después se recalcula cada DMS tocado (promedio de sus notas) y el criterio (promedio de sus DMS
/// con nota); si no hay ninguna nota, el criterio no cambia. El motivo nombra a los servidores sin datos. Un criterio de cubo, sin DMS, no cambia.
/// Devuelve cuántos servidores se agregaron.
pub fn completar_servidores_sin_registros(
    criterios: &mut [CriterioDelArchivo],
    universo: &BTreeMap<String, Vec<String>>,
) -> usize {
    let mut total = 0;
    for criterio in criterios.iter_mut() {
        if criterio.dms.is_empty() {
            continue;
        }
        let mut agregados: Vec<String> = Vec::new();
        let mut tocados: Vec<usize> = Vec::new();
        for (nombre_dms, servidores) in universo {
            let indice = match criterio.dms.iter().position(|dms| &dms.dms == nombre_dms) {
                Some(indice) => indice,
                None => {
                    criterio.dms.push(DmsDelArchivo {
                        dms: nombre_dms.clone(),
                        calificacion: None,
                        servidores: Vec::new(),
                    });
                    criterio.dms.len() - 1
                }
            };
            let mut anadio = false;
            for servidor in servidores {
                if criterio.dms[indice].servidores.iter().any(|existente| crate::backend::normalizar(&existente.servidor) == crate::backend::normalizar(servidor)) {
                    continue;
                }
                criterio.dms[indice].servidores.push(servidor_sin_registros(servidor));
                agregados.push(servidor.clone());
                anadio = true;
            }
            if anadio {
                tocados.push(indice);
            }
        }
        if agregados.is_empty() {
            continue;
        }
        total += agregados.len();
        for indice in tocados {
            let dms = &mut criterio.dms[indice];
            dms.calificacion = promedio_de_notas(dms.servidores.iter().map(|servidor| servidor.calificacion));
        }
        // Información actualizada es todo o nada: un servidor sin nota no cambia el resultado del criterio.
        if criterio.criterio != "Información actualizada" {
            if let Some(criterio_nuevo) = promedio_de_notas(criterio.dms.iter().map(|dms| dms.calificacion)) {
                criterio.calificacion = Some(criterio_nuevo);
            }
        }
    }
    total
}

#[cfg(test)]
mod pruebas {
    #[test]
    fn un_cinco_exacto_se_muestra_sin_decimales() {
        assert_eq!(format!("{:.2}", Nota(5.0)), "5");
        assert_eq!(format!("{:.0}", Nota(5.0)), "5");
        assert_eq!(format!("{:.2}", Nota(10.0)), "10.00");
        assert_eq!(format!("{:.2}", Nota(7.5)), "7.50");
        assert_eq!(format!("{}", Nota(2.5)), "2.50");
    }

    use super::*;

    #[test]
    fn el_criterio_promedia_servidores_y_no_dms() {
        // DMS X: 10, 10 y 10. DMS Y: 5. Por DMS sería 7.5; por servidor, 35 / 4 = 8.75. El que no tiene nota no cuenta.
        let dms = |nombre: &str, notas: &[Option<f64>]| DmsDelArchivo {
            dms: nombre.to_string(),
            calificacion: None,
            servidores: notas.iter().map(|nota| ServidorDelArchivo::con_nota("s", *nota)).collect(),
        };
        let mut criterios = vec![criterio_no_aplica("Homologación", "r", "m")];
        promediar_por_servidor(&mut criterios);
        assert_eq!(criterios[0].calificacion, None);
        criterios[0].dms = vec![dms("X", &[Some(10.0), Some(10.0), Some(10.0), None]), dms("Y", &[Some(5.0)])];
        promediar_por_servidor(&mut criterios);
        assert_eq!(criterios[0].calificacion, Some(8.75));
    }

    fn servidor(nombre: &str, calificacion: f64) -> ServidorDelArchivo {
        ServidorDelArchivo::basico(nombre, calificacion)
    }

    fn grupo(nombre: &str, calificacion: f64, servidores: Vec<ServidorDelArchivo>) -> DmsDelArchivo {
        DmsDelArchivo { dms: nombre.to_string(), calificacion: Some(calificacion), servidores }
    }

    fn criterio(nombre: &str, dms: Vec<DmsDelArchivo>) -> CriterioDelArchivo {
        CriterioDelArchivo {
            criterio: nombre.to_string(),
            calificacion: Some(0.0),
            motivo: "Motivo.".to_string(),
            regla: "Regla de prueba.".to_string(),
            tiempo_ms: None,
            tiempo_de_evaluacion: None,
            dms,
        }
    }

    fn universo(entradas: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        entradas
            .iter()
            .map(|(dms, servidores)| (dms.to_string(), servidores.iter().map(|s| s.to_string()).collect()))
            .collect()
    }

    #[test]
    fn un_servidor_sin_registros_queda_sin_nota_y_no_baja_el_dms() {
        let mut criterios = vec![criterio("Homologación", vec![grupo("BPRO", 10.0, vec![servidor("A", 10.0), servidor("B", 10.0)])])];

        let agregados = completar_servidores_sin_registros(&mut criterios, &universo(&[("BPRO", &["A", "B", "C"])]));

        assert_eq!(agregados, 1);
        let bpro = &criterios[0].dms[0];
        assert_eq!(bpro.servidores.len(), 3);
        assert_eq!((bpro.servidores[2].servidor.as_str(), bpro.servidores[2].calificacion), ("C", None));
        assert_eq!(bpro.servidores[2].sin_registros, Some(true));
        assert_eq!(bpro.calificacion, Some(10.0));
        assert_eq!(criterios[0].calificacion, Some(10.0));
        assert_eq!(criterios[0].motivo, "Motivo.", "el motivo no lista a los servidores sin registros");
    }

    #[test]
    fn un_dms_que_no_estaba_en_el_criterio_entra_sin_nota() {
        let mut criterios = vec![criterio("Homologación", vec![grupo("BPRO", 10.0, vec![servidor("A", 10.0)])])];

        completar_servidores_sin_registros(&mut criterios, &universo(&[("BPRO", &["A"]), ("TXT", &["D"])]));

        let txt = criterios[0].dms.iter().find(|dms| dms.dms == "TXT").expect("el DMS TXT entra");
        assert_eq!((txt.calificacion, txt.servidores.len()), (None, 1));
        assert_eq!(txt.servidores[0].calificacion, None);
        assert_eq!(criterios[0].calificacion, Some(10.0));
    }

    #[test]
    fn el_promedio_de_un_dms_solo_cuenta_las_notas_que_hay() {
        // A con 8 y B sin datos: el DMS queda en 8, no en 4.
        let mut criterios = vec![criterio("Homologación", vec![grupo("BPRO", 8.0, vec![servidor("A", 8.0)])])];

        completar_servidores_sin_registros(&mut criterios, &universo(&[("BPRO", &["A", "B"])]));

        assert_eq!(criterios[0].dms[0].calificacion, Some(8.0));
        assert_eq!(criterios[0].calificacion, Some(8.0));
    }

    #[test]
    fn un_dms_sin_ninguna_nota_queda_sin_calificacion_y_el_criterio_no_cambia() {
        let mut criterios = vec![criterio("Homologación", vec![grupo("BPRO", 6.0, vec![servidor("A", 6.0)])])];
        criterios[0].calificacion = Some(6.0);

        completar_servidores_sin_registros(&mut criterios, &universo(&[("TXT", &["Z"])]));

        let txt = criterios[0].dms.iter().find(|dms| dms.dms == "TXT").expect("TXT entra");
        assert_eq!(txt.calificacion, None);
        assert_eq!(criterios[0].calificacion, Some(6.0));
    }

    #[test]
    fn un_criterio_de_cubo_sin_dms_no_cambia() {
        let mut criterios = vec![criterio("Prefijos en claves de Clientes", vec![])];
        criterios[0].calificacion = Some(7.18);

        let agregados = completar_servidores_sin_registros(&mut criterios, &universo(&[("BPRO", &["A"])]));

        assert_eq!(agregados, 0);
        assert_eq!((criterios[0].calificacion, criterios[0].dms.len()), (Some(7.18), 0));
    }

    #[test]
    fn sin_servidores_que_agregar_no_cambia_ninguna_cifra() {
        let mut criterios = vec![criterio("Nulls, NA o vacíos", vec![grupo("BPRO", 6.72, vec![servidor("A", 7.33), servidor("B", 6.1)])])];
        criterios[0].calificacion = Some(6.72);

        let agregados = completar_servidores_sin_registros(&mut criterios, &universo(&[("BPRO", &["A", "B"])]));

        assert_eq!(agregados, 0);
        assert_eq!((criterios[0].calificacion, criterios[0].dms[0].calificacion), (Some(6.72), Some(6.72)));
        assert_eq!(criterios[0].motivo, "Motivo.");
    }

    #[test]
    fn informacion_actualizada_con_un_servidor_atrasado_sigue_en_minimo_tras_completar() {
        use crate::venta_autos::informacion_actualizada::{ServidorObservado, informacion_actualizada};
        let observados = vec![
            ServidorObservado { servidor: "A".to_string(), dias: vec!["2026/12/07".to_string()], unidades: 5, dms: "BPRO".to_string() },
            ServidorObservado { servidor: "B".to_string(), dias: vec!["2026/12/01".to_string()], unidades: 5, dms: "BPRO".to_string() },
        ];
        let esperado = chrono::NaiveDate::from_ymd_opt(2026, 12, 7).expect("fecha");
        let veredicto = informacion_actualizada(&observados, esperado);
        let mut criterios = vec![criterio_de_informacion(&veredicto)];

        completar_servidores_sin_registros(&mut criterios, &universo(&[("BPRO", &["A", "B", "C"])]));

        assert_eq!(criterios[0].calificacion, Some(5.0), "un servidor atrasado deja todo el criterio en mínimo (5)");
        assert_eq!(criterios[0].dms[0].calificacion, Some(7.5), "el DMS es promedio de servidores (10 y 5 mínimo)");
    }

    #[test]
    fn en_informacion_actualizada_el_servidor_sin_unidades_queda_sin_nota_y_sin_atrasado() {
        let mut criterios = vec![criterio("Información actualizada", vec![grupo("BPRO", 10.0, vec![servidor("A", 10.0)])])];

        completar_servidores_sin_registros(&mut criterios, &universo(&[("BPRO", &["A", "C"])]));

        let nuevo = criterios[0].dms[0].servidores.iter().find(|s| s.servidor == "C").expect("C entra");
        assert_eq!((nuevo.calificacion, nuevo.al_dia), (None, None));
    }

    /// Fila de homologación: servidor y, en orden, Compañía, Sucursal, Tipo de vehículo, Versión, Tipo de venta, Marca sucursal y VIN.
    fn fila_de_homologacion(servidor: &str, version: &str) -> Vec<Option<String>> {
        [servidor, "BMW", "BMW Interlomas", "Sedan", version, "Menudeo", "BMW", "WBA8E9C50JA123456"]
            .iter()
            .map(|valor| Some(valor.to_string()))
            .collect()
    }

    fn dms_de_dos(a: &str, b: &str) -> BTreeMap<String, String> {
        [(a.to_string(), "BPRO".to_string()), (b.to_string(), "BPRO".to_string())].into_iter().collect()
    }

    #[test]
    fn la_forma_anterior_sigue_y_los_items_van_todos_aunque_cumplan() {
        let filas = vec![fila_de_homologacion("BYD Interlomas", "NA"), fila_de_homologacion("KIA Coapa", "320i")];
        let veredicto = crate::venta_autos::homologacion::homologacion(&filas, &dms_de_dos("BYD Interlomas", "KIA Coapa"));
        let json = serde_json::to_value(criterio_de_homologacion(&veredicto)).expect("json");

        // Forma anterior: mismos nombres y tipos.
        assert_eq!(json["criterio"], "Homologación");
        assert!(json["calificacion"].is_number());
        assert!(json["motivo"].is_string());
        let servidores = json["dms"][0]["servidores"].as_array().expect("servidores");
        let kia = servidores.iter().find(|s| s["servidor"] == "KIA Coapa").expect("KIA");
        assert!(kia["calificacion"].is_number());

        // El servidor que cumple manda sus 7 dimensiones, con cifras.
        let items = kia["items"].as_array().expect("items");
        assert_eq!(items.len(), 7);
        assert_eq!(items[0]["dimension"], "Compañía");
        assert_eq!(items[0]["cumple"], true);
        assert_eq!(items[0]["filas_con_na"], 0);
        assert_eq!(items[0]["filas_evaluadas"], 1);
        assert_eq!(kia["filas_evaluadas"], 1);

        // Campos nuevos: la regla del criterio y el servidor con NA lo dice en su nota.
        assert_eq!(
            json["regla"],
            "Cada dimensión debe tener 0 filas con NA (texto «NA» o «N/A»). Solo se evalúan las filas con unidades distintas de 0. El servidor vale 10 si todo cumple y 5 si algo falla."
        );
        let byd = servidores.iter().find(|s| s["servidor"] == "BYD Interlomas").expect("BYD");
        assert!(byd["nota"].as_str().expect("nota").contains("Versión"));
    }

    #[test]
    fn un_servidor_sin_registros_no_manda_el_resto_de_su_detalle() {
        let mut criterios = vec![criterio("Homologación", vec![grupo("BPRO", 10.0, vec![servidor("A", 10.0)])])];
        completar_servidores_sin_registros(&mut criterios, &universo(&[("BPRO", &["A", "C"])]));

        let json = serde_json::to_value(&criterios[0]).expect("json");
        let c = json["dms"][0]["servidores"]
            .as_array()
            .expect("servidores")
            .iter()
            .find(|s| s["servidor"] == "C")
            .expect("C");
        assert_eq!(c["calificacion"], serde_json::Value::Null);
        assert_eq!(c["sin_registros"], true);
        assert!(c.get("filas_evaluadas").is_none(), "sin registros no manda filas_evaluadas");
        assert!(c.get("items").is_none(), "sin registros no manda items");
    }

    #[test]
    fn una_lectura_incompleta_pone_los_conteos_en_null_y_lo_dice_en_el_motivo() {
        let filas = vec![fila_de_homologacion("KIA Coapa", "320i")];
        let veredicto = crate::venta_autos::homologacion::homologacion(&filas, &dms_de_dos("KIA Coapa", "KIA Coapa"));
        let mut criterio = criterio_de_homologacion(&veredicto);
        marcar_lectura_incompleta(&mut criterio, "homologación");

        let json = serde_json::to_value(&criterio).expect("json");
        let kia = &json["dms"][0]["servidores"][0];
        assert_eq!(kia["calificacion"], 10.0, "la calificación no cambia");
        assert_eq!(kia["filas_evaluadas"], serde_json::Value::Null);
        assert_eq!(kia["items"][0]["filas_evaluadas"], serde_json::Value::Null);
        assert!(json["motivo"].as_str().expect("motivo").contains("quedó incompleta"));
    }

    fn filas_de_inventario() -> Vec<crate::inventario_autos::informacion_actualizada::FilaDeInventario> {
        use crate::inventario_autos::informacion_actualizada::FilaDeInventario;
        let fila = |sucursal: &str, fecha: &str, unidades: f64| FilaDeInventario {
            servidor: "A".into(),
            sucursal: Some(sucursal.into()),
            fecha: fecha.into(),
            unidades,
        };
        vec![fila("Norte", "2026-12-10", 12.0), fila("Sur", "2026-11-30", 4.0)]
    }

    #[test]
    fn inventario_autos_con_fin_op_manda_el_servidor_y_las_sucursales_en_el_criterio() {
        use crate::inventario_autos::informacion_actualizada::{informacion_actualizada_fin_op, observar};
        let dms = std::collections::BTreeMap::from([("A".to_string(), "BPRO".to_string())]);
        let hoy = NaiveDate::from_ymd_opt(2026, 12, 10).expect("fecha");
        let esperada = NaiveDate::from_ymd_opt(2026, 12, 9).expect("fecha");
        let veredicto = informacion_actualizada_fin_op(
            &observar(&filas_de_inventario(), &dms),
            &[],
            esperada,
            hoy,
            &std::collections::BTreeMap::new(),
        );
        let json = serde_json::to_value(criterio_de_informacion_de_inventario(&veredicto)).expect("json");
        let a = &json["dms"][0]["servidores"][0];
        // La FechaFinOP de hoy vale 10; solo cuentan las unidades de esa fecha.
        assert_eq!(a["filas_evaluadas"], 12);
        assert_eq!(a["calificacion"], 10.0);
        assert_eq!(a["al_dia"], true);
        assert_eq!(a["ultimo_dia"], "2026/12/10");
        assert_eq!(a["sucursales"][0]["sucursal"], "Norte");
        assert_eq!(a["sucursales"][0]["ultimo_movimiento"], "2026/12/10");
        assert_eq!(a["sucursales"][0]["al_dia"], true);
        assert_eq!(a["sucursales"][1]["sucursal"], "Sur");
        assert!(a["sucursales"][1].get("ultimo_movimiento").is_none(), "la ruta A no manda una fecha máxima");
        assert_eq!(a["sucursales"][1]["al_dia"], false);
        assert!(a["nota"].as_str().expect("nota").contains("Sucursales atrasadas: Sur."));
        let regla = json["regla"].as_str().expect("regla");
        assert!(regla.starts_with("Se usa FechaFinOP"), "{regla}");
        assert!(regla.contains("Cargas de noche"), "{regla}");
    }

    #[test]
    fn inventario_autos_sin_fin_op_manda_la_fecha_maxima_por_servidor() {
        use crate::inventario_autos::informacion_actualizada::{informacion_actualizada_entrada_inv, observar};
        let dms = std::collections::BTreeMap::from([("A".to_string(), "BPRO".to_string())]);
        let hoy = NaiveDate::from_ymd_opt(2026, 12, 10).expect("fecha");
        let veredicto = informacion_actualizada_entrada_inv(&observar(&filas_de_inventario(), &dms), &[], hoy, hoy);
        let json = serde_json::to_value(criterio_de_informacion_de_inventario(&veredicto)).expect("json");
        let a = &json["dms"][0]["servidores"][0];
        assert_eq!(a["filas_evaluadas"], 12);
        assert_eq!(a["calificacion"], 10.0);
        assert_eq!(a["ultimo_dia"], "2026/12/10");
        assert_eq!(a["sucursales"][1]["ultimo_movimiento"], "2026/11/30");
        assert!(a["nota"].as_str().expect("nota").contains("Sur (última fecha 2026/11/30)"));
        let regla = json["regla"].as_str().expect("regla");
        assert!(regla.starts_with("Se usa Fecha Entrada Inventario"), "{regla}");
    }

    #[test]
    fn informacion_actualizada_manda_las_unidades_de_la_ventana_como_filas_evaluadas() {
        use crate::venta_autos::informacion_actualizada::{ServidorObservado, informacion_actualizada};
        let observados = vec![ServidorObservado {
            servidor: "A".into(),
            dias: vec!["2026/12/10".into()],
            unidades: 7,
            dms: "BPRO".into(),
        }];
        let veredicto = informacion_actualizada(&observados, NaiveDate::from_ymd_opt(2026, 12, 10).expect("fecha"));
        let json = serde_json::to_value(criterio_de_informacion(&veredicto)).expect("json");
        let a = &json["dms"][0]["servidores"][0];
        assert_eq!(a["filas_evaluadas"], 7);
        assert_eq!(a["calificacion"], 10.0);
        assert_eq!(a["al_dia"], true);
        assert!(json["regla"].as_str().expect("regla").starts_with("Todo o nada"));
    }
}

/// Arma el bloque del cubo con sus criterios.
/// Quita los decimales cero de las calificaciones dentro de una nota: «sacó 5.00» pasa a «sacó 5»; «sacó 8.50» pasa a
/// «sacó 8.5»; «sacó 8.33» se queda igual. Aplica a «sacó» y «obtuvo», tanto en las notas del agente como en las
/// reescritas por Claude Code.
pub fn normalizar_calificaciones(nota: &str) -> String {
    const MARCAS: [&str; 2] = ["sacó ", "obtuvo "];
    let mut resultado = String::with_capacity(nota.len());
    let mut resto = nota;
    loop {
        let siguiente = MARCAS
            .iter()
            .filter_map(|marca| resto.find(marca).map(|indice| (indice, marca.len())))
            .min_by_key(|(indice, _)| *indice);
        let Some((indice, largo)) = siguiente else {
            resultado.push_str(resto);
            return resultado;
        };
        let corte = indice + largo;
        resultado.push_str(&resto[..corte]);
        let despues = &resto[corte..];
        // Un número son dígitos, y un punto solo cuenta si va seguido de dígitos (así «sacó 5.» conserva su punto).
        let enteros = despues.bytes().take_while(|b| b.is_ascii_digit()).count();
        let mut largo = enteros;
        if enteros > 0 && despues[enteros..].starts_with('.') {
            let decimales = despues[enteros + 1..].bytes().take_while(|b| b.is_ascii_digit()).count();
            if decimales > 0 {
                largo = enteros + 1 + decimales;
            }
        }
        resultado.push_str(&sin_ceros(&despues[..largo]));
        resto = &despues[largo..];
    }
}

/// «5.00» → «5»; «8.50» → «8.5»; «8.33» y «5» no cambian.
fn sin_ceros(numero: &str) -> String {
    let Some((entero, decimal)) = numero.split_once('.') else {
        return numero.to_string();
    };
    let decimal = decimal.trim_end_matches('0');
    if decimal.is_empty() { entero.to_string() } else { format!("{entero}.{decimal}") }
}

pub fn cubo(
    nombre: &str,
    hoy: NaiveDate,
    fecha_esperada: NaiveDate,
    criterios: Vec<CriterioDelArchivo>,
) -> CuboDelArchivo {
    let tiempo_ms_total: u128 = criterios.iter().filter_map(|c| c.tiempo_ms).sum();
    let mut criterios = criterios;
    for criterio in criterios.iter_mut() {
        // Un criterio sin ningún DMS no tuvo filas que calificar (cubo vacío en el periodo): queda sin nota, con su motivo. Sin esto
        // las calificaciones mínimas (el piso de 5) lo convertían en un 5 que nadie ganó.
        if criterio.dms.is_empty() {
            criterio.calificacion = None;
        }
        for dms in criterio.dms.iter_mut() {
            for servidor in dms.servidores.iter_mut() {
                if let Some(nota) = servidor.nota.as_mut() {
                    *nota = normalizar_calificaciones(nota.as_str());
                }
            }
        }
    }
    crate::explicacion::explicar(nombre, &mut criterios);
    CuboDelArchivo {
        nombre: nombre.to_string(),
        dia_evaluado: formato_dia(hoy),
        fecha_esperada: formato_dia(fecha_esperada),
        tiempo_de_evaluacion: Some(formato_de_tiempo(std::time::Duration::from_millis(tiempo_ms_total.min(u64::MAX as u128) as u64))),
        tiempo_ms: Some(tiempo_ms_total),
        criterios,
    }
}

/// Lectura incompleta (Artus cortó y no se pudo repartir): no se pueden contar las filas de ese criterio.
/// Los conteos quedan en `null` y el motivo lo dice. Las calificaciones no se tocan.
pub fn marcar_lectura_incompleta(criterio: &mut CriterioDelArchivo, lectura: &str) {
    for dms in criterio.dms.iter_mut() {
        for servidor in dms.servidores.iter_mut() {
            if servidor.filas_evaluadas.is_some() {
                servidor.filas_evaluadas = Some(None);
            }
            if let Some(items) = servidor.items.as_mut() {
                for item in items.iter_mut() {
                    item.filas_evaluadas = None;
                }
            }
            if let Some(campos) = servidor.campos.as_mut() {
                for campo in campos.iter_mut() {
                    campo.filas_evaluadas = None;
                }
            }
            if let Some(companias) = servidor.companias.as_mut() {
                for compania in companias.iter_mut() {
                    compania.filas_evaluadas = None;
                }
            }
        }
    }
    criterio.motivo.push_str(&format!(
        " La lectura de {lectura} quedó incompleta (Artus corta en 5000 filas): no se pudieron contar las filas evaluadas (null)."
    ));
}

/// Criterio «Información actualizada»: cubo → criterio → DMS → servidores.
pub fn criterio_de_informacion(veredicto: &VeredictoInformacion) -> CriterioDelArchivo {
    CriterioDelArchivo {
        tiempo_ms: None,
        tiempo_de_evaluacion: None,
        criterio: "Información actualizada".to_string(),
        regla: "Todo o nada: el criterio vale 10 solo si todos sus servidores tienen su último día con unidades en el día hábil anterior o después. Con uno que no llega, vale 5 (calificación mínima). Un servidor sin información en la ventana no se califica y su nota dice su última fecha de información.".to_string(),
        calificacion: Some(veredicto.calificacion),
        motivo: veredicto.motivo.clone(),
        dms: veredicto
            .dms
            .iter()
            .map(|dms| DmsDelArchivo {
                dms: dms.dms.clone(),
                calificacion: dms.calificacion,
                servidores: dms
                    .servidores
                    .iter()
                    .map(|servidor| ServidorDelArchivo {
                        ultimo_dia: servidor.ultimo_dia.map(formato_dia),
                        al_dia: servidor.calificacion.map(|_| servidor.al_dia),
                        filas_evaluadas: servidor.calificacion.map(|_| Some(servidor.filas_evaluadas)),
                        nota: servidor.nota.clone(),
                        ..ServidorDelArchivo::con_nota(&servidor.servidor, servidor.calificacion)
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Criterio «Información actualizada» de Venta Servicio y Refacciones (sobre Venta $): misma forma que el de Venta Autos.
pub fn criterio_de_informacion_de_servicio(
    veredicto: &crate::venta_servicio_refacciones::informacion_actualizada::Veredicto,
) -> CriterioDelArchivo {
    CriterioDelArchivo {
        tiempo_ms: None,
        tiempo_de_evaluacion: None,
        criterio: "Información actualizada".to_string(),
        regla: "Todo o nada, sobre el indicador de Venta ($): el criterio vale 10 solo si todos sus servidores tienen su último día con venta en el día hábil anterior o después. Con uno que no llega, vale 5 (calificación mínima). Un servidor sin información en la ventana no se califica y su nota dice su última fecha de información.".to_string(),
        calificacion: Some(veredicto.calificacion),
        motivo: veredicto.motivo.clone(),
        dms: veredicto
            .dms
            .iter()
            .map(|dms| DmsDelArchivo {
                dms: dms.dms.clone(),
                calificacion: dms.calificacion,
                servidores: dms
                    .servidores
                    .iter()
                    .map(|servidor| ServidorDelArchivo {
                        ultimo_dia: servidor.ultimo_dia.map(formato_dia),
                        al_dia: servidor.calificacion.map(|_| servidor.al_dia),
                        filas_evaluadas: servidor.calificacion.map(|_| Some(servidor.filas_evaluadas)),
                        nota: servidor.nota.clone(),
                        ..ServidorDelArchivo::con_nota(&servidor.servidor, servidor.calificacion)
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Texto de la regla de «Información actualizada» de Inventario Autos, según las rutas que usaron los servidores.
fn regla_de_informacion_de_inventario(
    rutas: &std::collections::BTreeSet<crate::inventario_autos::informacion_actualizada::Ruta>,
) -> &'static str {
    use crate::inventario_autos::informacion_actualizada::Ruta;
    match (rutas.contains(&Ruta::FechaFinOp), rutas.contains(&Ruta::FechaEntradaInv)) {
        (true, false) => REGLA_FECHA_FIN_OP,
        (false, true) => REGLA_FECHA_ENTRADA,
        _ => REGLA_MIXTA,
    }
}

/// Las rutas que usaron los servidores del veredicto.
fn rutas_de(
    veredicto: &crate::inventario_autos::informacion_actualizada::Veredicto,
) -> std::collections::BTreeSet<crate::inventario_autos::informacion_actualizada::Ruta> {
    veredicto.dms.iter().flat_map(|dms| dms.servidores.iter().map(|servidor| servidor.ruta)).collect()
}

const REGLA_FECHA_FIN_OP: &str = "Se usa FechaFinOP, con existencia distinta de 0. Por servidor: 10 si su FechaFinOP es hoy. Si es la del día hábil anterior: 10 si el servidor corre antes de medianoche y 5 si corre después o no hay dato de su horario. Cualquier otra fecha: 5. El horario sale de «Cargas de noche» del backend (cuenta el tramo con más ejecuciones). El DMS y el cubo promedian. Un servidor sin movimientos en el mes en curso no se califica.";
const REGLA_FECHA_ENTRADA: &str = "Se usa Fecha Entrada Inventario, con existencia distinta de 0 y la fecha máxima por servidor. 10 si es el día hábil anterior o después; 9 si está dentro de los últimos 7 días hábiles; 8 si es del mes en curso; 7 si es del mes anterior; 5 en cualquier otro caso. El DMS y el cubo promedian. Un servidor sin movimientos en el mes en curso no se califica.";
const REGLA_MIXTA: &str = "Cada servidor usa la ruta de su DMS. SIA, QUITER e INTEGRAL van por Fecha Entrada Inventario; los demás van por FechaFinOP si el cubo la trae, y por Fecha Entrada Inventario si no. Con FechaFinOP: 10 si es hoy; si es el día hábil anterior, 10 si el servidor corre antes de medianoche y 5 si corre después o no hay dato; cualquier otra fecha, 5. Con Fecha Entrada Inventario (fecha máxima por servidor): 10 si es el día hábil anterior o después; 9 si está dentro de los últimos 7 días hábiles; 8 si es del mes en curso; 7 si es del mes anterior; 5 en otro caso. El DMS y el cubo promedian. Un servidor sin movimientos en el mes en curso no se califica.";

/// Criterio «Información actualizada» de Inventario Autos: calificación del servidor por la ruta del cubo (FechaFinOP o
/// Fecha Entrada Inventario), con el detalle por sucursal en las notas.
pub fn criterio_de_informacion_de_inventario(
    veredicto: &crate::inventario_autos::informacion_actualizada::Veredicto,
) -> CriterioDelArchivo {
    CriterioDelArchivo {
        tiempo_ms: None,
        tiempo_de_evaluacion: None,
        criterio: "Información actualizada".to_string(),
        regla: regla_de_informacion_de_inventario(&rutas_de(veredicto)).to_string(),
        calificacion: Some(veredicto.calificacion),
        motivo: veredicto.motivo.clone(),
        dms: veredicto
            .dms
            .iter()
            .map(|dms| DmsDelArchivo {
                dms: dms.dms.clone(),
                calificacion: dms.calificacion,
                servidores: dms
                    .servidores
                    .iter()
                    .map(|servidor| ServidorDelArchivo {
                        ultimo_dia: servidor.ultimo_dia.map(formato_dia),
                        al_dia: servidor.calificacion.map(|_| servidor.al_dia),
                        filas_evaluadas: servidor.calificacion.map(|_| Some(servidor.unidades)),
                        nota: servidor.nota.clone(),
                        sucursales: (!servidor.sucursales.is_empty()).then(|| {
                            servidor
                                .sucursales
                                .iter()
                                .map(|sucursal| SucursalDelArchivo {
                                    sucursal: sucursal.sucursal.clone(),
                                    ultimo_movimiento: sucursal.ultimo_movimiento.map(formato_dia),
                                    al_dia: sucursal.al_dia,
                                })
                                .collect()
                        }),
                        ..ServidorDelArchivo::con_nota(&servidor.servidor, servidor.calificacion)
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// «Información actualizada» de Objetivos Autos y Objetivos Servicio (FechaFinOP), con su texto. Sin ningún servidor
/// calificado queda sin nota.
pub fn criterio_de_informacion_de_objetivo(
    veredicto: &crate::inventario_autos::informacion_actualizada::Veredicto,
) -> CriterioDelArchivo {
    let mut criterio = criterio_de_informacion_de_inventario(veredicto);
    criterio.regla = crate::objetivo_autos::reglas::REGLA_DE_INFORMACION.to_string();
    let motivo = criterio.motivo.replace(" El DMS y el cubo promedian.", "");
    // A los que no se califican los nombra, con su porqué, `reglas::explicar_lo_no_evaluado`.
    criterio.motivo = match motivo.find(" servidor(es) sin movimientos") {
        Some(hasta) => motivo[..motivo[..hasta].rfind('.').map_or(0, |punto| punto + 1)].to_string(),
        None => motivo,
    };
    if veredicto.dms.iter().all(|dms| dms.calificacion.is_none()) {
        criterio.calificacion = None;
    }
    criterio
}

/// La calificación de cada criterio es la suma de las notas de todos sus servidores entre cuántos se calificaron (no el
/// promedio de los DMS). Cada DMS sigue siendo el promedio de sus servidores. Un criterio sin servidores con nota no
/// cambia.
pub fn promediar_por_servidor(criterios: &mut [CriterioDelArchivo]) {
    for criterio in criterios.iter_mut() {
        let notas = criterio.dms.iter().flat_map(|dms| dms.servidores.iter().map(|servidor| servidor.calificacion));
        if let Some(promedio) = promedio_de_notas(notas) {
            criterio.calificacion = Some(promedio);
        }
    }
}

/// Criterio «Información actualizada» de Inventario Refacciones: el peor de los tres campos de fecha de cada servidor,
/// con su nota por campo.
pub fn criterio_de_informacion_de_refacciones(
    veredicto: &crate::inventario_refacciones::informacion_actualizada::Veredicto,
) -> CriterioDelArchivo {
    CriterioDelArchivo {
        tiempo_ms: None,
        tiempo_de_evaluacion: None,
        criterio: "Información actualizada".to_string(),
        regla: crate::inventario_refacciones::informacion_actualizada::REGLA_TEXTO.to_string(),
        calificacion: Some(veredicto.calificacion),
        motivo: veredicto.motivo.clone(),
        dms: veredicto
            .dms
            .iter()
            .map(|dms| DmsDelArchivo {
                dms: dms.dms.clone(),
                calificacion: dms.calificacion,
                servidores: dms
                    .servidores
                    .iter()
                    .map(|servidor| ServidorDelArchivo {
                        nota: (!servidor.nota.is_empty()).then(|| servidor.nota.clone()),
                        ..ServidorDelArchivo::con_nota(&servidor.servidor, servidor.calificacion)
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Criterio «Información actualizada» de Objetivos Autos, Objetivos Servicio y Lealtad Predictivo: la FechaFinOP de cada
/// servidor debe ser la del día actual (10) o no (5).
pub fn criterio_de_informacion_de_fin_op(veredicto: &crate::informacion_fin_op::Veredicto) -> CriterioDelArchivo {
    CriterioDelArchivo {
        tiempo_ms: None,
        tiempo_de_evaluacion: None,
        criterio: "Información actualizada".to_string(),
        regla: crate::informacion_fin_op::REGLA_TEXTO.to_string(),
        calificacion: veredicto.calificacion,
        motivo: veredicto.motivo.clone(),
        dms: veredicto
            .dms
            .iter()
            .map(|dms| DmsDelArchivo {
                dms: dms.dms.clone(),
                calificacion: dms.calificacion,
                servidores: dms
                    .servidores
                    .iter()
                    .map(|servidor| ServidorDelArchivo {
                        ultimo_dia: servidor.ultimo_dia.map(formato_dia),
                        al_dia: Some(servidor.al_dia),
                        filas_evaluadas: Some(Some(servidor.filas)),
                        nota: Some(servidor.nota.clone()),
                        ..ServidorDelArchivo::con_nota(&servidor.servidor, Some(servidor.calificacion))
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Criterio «Homologación» con examen por DMS (Lealtad, CxC, Finanzas y Venta vs inventario). La nota de cada servidor dice
/// cómo le fue en sus propias filas.
pub fn criterio_de_homologacion_de_objetivo(
    veredicto: &crate::objetivo_autos::homologacion::Veredicto,
) -> CriterioDelArchivo {
    CriterioDelArchivo {
        tiempo_ms: None,
        tiempo_de_evaluacion: None,
        criterio: "Homologación".to_string(),
        // Cada cubo pone su regla.
        regla: String::new(),
        calificacion: veredicto.calificacion,
        motivo: veredicto.motivo.clone(),
        dms: veredicto
            .dms
            .iter()
            .map(|dms| DmsDelArchivo {
                dms: dms.dms.clone(),
                calificacion: dms.examen.as_ref().map(|e| e.calificacion),
                servidores: dms
                    .servidores
                    .iter()
                    .map(|servidor| ServidorDelArchivo {
                        nota: servidor.examen.as_ref().map(|e| e.motivo.clone()),
                        ..ServidorDelArchivo::con_nota(&servidor.servidor, servidor.examen.as_ref().map(|e| e.calificacion))
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Criterio «Lealtad predictivo» (consideración del modelo): los 4 tipos de razón de próximo servicio. El nombre es el que
/// reconoce el backend (`lealtad predictivo` → `predictive_loyalty`). La nota de cada servidor dice cómo le fue en sus
/// propias filas.
pub fn criterio_de_lealtad_predictivo(
    veredicto: &crate::lealtad_predictivo::consideraciones_del_modelo::Veredicto,
) -> CriterioDelArchivo {
    CriterioDelArchivo {
        tiempo_ms: None,
        tiempo_de_evaluacion: None,
        criterio: "Lealtad predictivo".to_string(),
        regla: crate::lealtad_predictivo::consideraciones_del_modelo::REGLA_TEXTO.to_string(),
        calificacion: veredicto.calificacion,
        motivo: veredicto.motivo.clone(),
        dms: veredicto
            .dms
            .iter()
            .map(|dms| DmsDelArchivo {
                dms: dms.dms.clone(),
                calificacion: dms.examen.as_ref().map(|e| e.calificacion),
                servidores: dms
                    .servidores
                    .iter()
                    .map(|servidor| ServidorDelArchivo {
                        nota: servidor.examen.as_ref().map(|e| e.nota.clone()),
                        ..ServidorDelArchivo::con_nota(&servidor.servidor, servidor.examen.as_ref().map(|e| e.calificacion))
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Criterio «Prefijos en dimensiones claves» de Lealtad Predictivo: la regla de Venta Autos sobre la dimensión Clientes.
pub fn criterio_de_prefijos_de_lealtad(veredicto: &crate::venta_autos::prefijos_claves::Veredicto) -> CriterioDelArchivo {
    CriterioDelArchivo {
        criterio: "Prefijos en dimensiones claves".to_string(),
        regla: crate::lealtad_predictivo::prefijos_claves::REGLA_TEXTO.to_string(),
        ..criterio_de_prefijos(veredicto)
    }
}

/// Criterio «Prefijos en dimensiones claves» de CxC: la regla de Venta Autos sobre la dimensión Clientes.
pub fn criterio_de_prefijos_de_cxc(veredicto: &crate::venta_autos::prefijos_claves::Veredicto) -> CriterioDelArchivo {
    CriterioDelArchivo {
        criterio: "Prefijos en dimensiones claves".to_string(),
        regla: crate::cxc::prefijos_claves::REGLA_TEXTO.to_string(),
        ..criterio_de_prefijos(veredicto)
    }
}

/// Criterio de Finanzas calculado por servidor (información negativa o positiva y las tres consideraciones del cubo):
/// `nombre` es el que reconoce el backend o el frontend y `regla` la frase de la regla. Cada servidor lleva su nota y
/// cuántos elementos se revisaron.
pub fn criterio_de_finanzas(nombre: &str, regla: &str, resultado: &crate::finanzas::Resultado) -> CriterioDelArchivo {
    CriterioDelArchivo {
        tiempo_ms: None,
        tiempo_de_evaluacion: None,
        criterio: nombre.to_string(),
        regla: regla.to_string(),
        calificacion: resultado.calificacion,
        motivo: resultado.motivo.clone(),
        dms: resultado
            .dms
            .iter()
            .map(|dms| DmsDelArchivo {
                dms: dms.dms.clone(),
                calificacion: dms.calificacion,
                servidores: dms
                    .servidores
                    .iter()
                    .map(|servidor| ServidorDelArchivo {
                        nota: Some(servidor.nota.clone()),
                        filas_evaluadas: Some(Some(servidor.revisados)),
                        ..ServidorDelArchivo::basico(&servidor.servidor, servidor.calificacion)
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Criterio sin calificación porque el cubo no trae lo que pide: «No aplica» con su motivo (sin DMS ni servidores).
pub fn criterio_no_aplica(criterio: &str, regla: &str, motivo: &str) -> CriterioDelArchivo {
    CriterioDelArchivo {
        tiempo_ms: None,
        tiempo_de_evaluacion: None,
        criterio: criterio.to_string(),
        regla: regla.to_string(),
        calificacion: None,
        motivo: format!("No aplica: {motivo}."),
        dms: Vec::new(),
    }
}

/// Criterio «Información duplicada» de Venta Servicio y Refacciones.
pub fn criterio_de_duplicados_de_servicio(
    veredicto: &crate::venta_servicio_refacciones::informacion_duplicada::Veredicto,
) -> CriterioDelArchivo {
    CriterioDelArchivo {
        tiempo_ms: None,
        tiempo_de_evaluacion: None,
        criterio: "Información duplicada".to_string(),
        regla: "Sobre Cantidad Ordenes Reparacion Facturadas, agrupado por compañía, sucursal, folio de orden y folio de factura, la suma no debe ser mayor a 1. Las filas sin folio de orden o de factura no se evalúan. El servidor vale 10 si ningún grupo se repite y 5 si alguno sí.".to_string(),
        calificacion: Some(veredicto.calificacion),
        motivo: veredicto.motivo.clone(),
        dms: veredicto
            .dms
            .iter()
            .map(|dms| DmsDelArchivo {
                dms: dms.dms.clone(),
                calificacion: Some(dms.calificacion),
                servidores: dms
                    .servidores
                    .iter()
                    .map(|servidor| ServidorDelArchivo {
                        grupos_evaluados: Some(servidor.grupos_evaluados),
                        ordenes_duplicadas: Some(servidor.duplicados.clone()),
                        nota: Some(servidor.nota.clone()),
                        filas_evaluadas: Some(Some(servidor.filas_evaluadas)),
                        ..ServidorDelArchivo::basico(&servidor.servidor, servidor.calificacion)
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Criterio «Homologación»: cubo → criterio → DMS → servidores → ítems.
pub fn criterio_de_homologacion(veredicto: &VeredictoHomologacion) -> CriterioDelArchivo {
    CriterioDelArchivo {
        tiempo_ms: None,
        tiempo_de_evaluacion: None,
        criterio: "Homologación".to_string(),
        regla: "Cada dimensión debe tener 0 filas con NA (texto «NA» o «N/A»). Solo se evalúan las filas con unidades distintas de 0. El servidor vale 10 si todo cumple y 5 si algo falla.".to_string(),
        calificacion: Some(veredicto.calificacion),
        motivo: veredicto.motivo.clone(),
        dms: veredicto
            .dms
            .iter()
            .map(|dms| DmsDelArchivo {
                dms: dms.dms.clone(),
                calificacion: Some(dms.calificacion),
                servidores: dms
                    .servidores
                    .iter()
                    .map(|servidor| ServidorDelArchivo {
                        items: Some(servidor.items.clone()),
                        nota: Some(servidor.nota.clone()),
                        filas_evaluadas: Some(Some(servidor.filas_evaluadas)),
                        ..ServidorDelArchivo::basico(&servidor.servidor, servidor.calificacion)
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Criterio «Información duplicada»: cubo → criterio → DMS → servidores → grupos duplicados.
pub fn criterio_de_duplicados(veredicto: &VeredictoDuplicados) -> CriterioDelArchivo {
    CriterioDelArchivo {
        tiempo_ms: None,
        tiempo_de_evaluacion: None,
        criterio: "Información duplicada".to_string(),
        regla: "Un VIN por sucursal y compañía, sin Intercambio, no debe sumar más de 1 unidad. Las filas sin VIN no se evalúan; un VIN «NA» sí se agrupa. El servidor vale 10 si ningún VIN se repite y 5 si alguno sí.".to_string(),
        calificacion: Some(veredicto.calificacion),
        motivo: veredicto.motivo.clone(),
        dms: veredicto
            .dms
            .iter()
            .map(|dms| DmsDelArchivo {
                dms: dms.dms.clone(),
                calificacion: Some(dms.calificacion),
                servidores: dms
                    .servidores
                    .iter()
                    .map(|servidor| ServidorDelArchivo {
                        grupos_evaluados: Some(servidor.grupos_evaluados),
                        duplicados: Some(servidor.duplicados.clone()),
                        nota: Some(servidor.nota.clone()),
                        filas_evaluadas: Some(Some(servidor.filas_evaluadas)),
                        ..ServidorDelArchivo::basico(&servidor.servidor, servidor.calificacion)
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Criterio «Información negativa o positiva»: cubo → criterio → DMS → servidores → compañías.
pub fn criterio_de_negativa_o_positiva(veredicto: &VeredictoNegativaPositiva) -> CriterioDelArchivo {
    CriterioDelArchivo {
        tiempo_ms: None,
        tiempo_de_evaluacion: None,
        criterio: "Información negativa o positiva".to_string(),
        regla: "Cancelaciones ÷ Total de unidades vendidas netas (todos los movimientos), sin signo: por compañía no debe pasar del 10 %, con tope de 100 %. El servidor vale 10 si todas las compañías cumplen y 5 si alguna no.".to_string(),
        calificacion: Some(veredicto.calificacion),
        motivo: veredicto.motivo.clone(),
        dms: veredicto
            .dms
            .iter()
            .map(|dms| DmsDelArchivo {
                dms: dms.dms.clone(),
                calificacion: Some(dms.calificacion),
                servidores: dms
                    .servidores
                    .iter()
                    .map(|servidor| ServidorDelArchivo {
                        companias: Some(servidor.companias.clone()),
                        nota: Some(servidor.nota.clone()),
                        filas_evaluadas: Some(Some(servidor.filas_evaluadas)),
                        ..ServidorDelArchivo::basico(&servidor.servidor, servidor.calificacion)
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Criterio «Nulls, NA o vacíos»: cubo → criterio → DMS → servidores → ítems.
pub fn criterio_de_nulls(veredicto: &crate::venta_autos::nulls_na_vacios::Veredicto) -> CriterioDelArchivo {
    CriterioDelArchivo {
        tiempo_ms: None,
        tiempo_de_evaluacion: None,
        criterio: "Nulls, NA o vacíos".to_string(),
        regla: "Todo lo que usa la evaluación (las dimensiones, el VIN, el tipo de movimiento y los campos de fecha) debe tener 0 filas con nulo, vacío, «NULL» o *NA; Nuevo/usado solo «AUTOS NUEVOS» o «AUTOS USADOS». Se evalúan las filas con unidades distintas de 0; lo que Formato de datos lee de las fechas cuenta aunque la fila no tenga unidades. El servidor vale 10 si todo cumple y 5 si algo falla.".to_string(),
        calificacion: Some(veredicto.calificacion),
        motivo: veredicto.motivo.clone(),
        dms: veredicto
            .dms
            .iter()
            .map(|dms| DmsDelArchivo {
                dms: dms.dms.clone(),
                calificacion: Some(dms.calificacion),
                servidores: dms
                    .servidores
                    .iter()
                    .map(|servidor| ServidorDelArchivo {
                        items: Some(servidor.items.clone()),
                        nota: Some(servidor.nota.clone()),
                        filas_evaluadas: Some(Some(servidor.filas_evaluadas)),
                        ..ServidorDelArchivo::basico(&servidor.servidor, servidor.calificacion)
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Criterio «Nulls, NA o vacíos» de Venta Servicio y Refacciones.
pub fn criterio_de_nulls_de_servicio(veredicto: &crate::venta_autos::nulls_na_vacios::Veredicto) -> CriterioDelArchivo {
    CriterioDelArchivo {
        regla: "Todo lo que usa la evaluación (las dimensiones, Marca sucursal, Clase Tipo Orden, los folios de orden y de factura, el tipo de movimiento y los campos de fecha) debe tener 0 filas con nulo, vacío, «NULL» o *NA. Tipo venta Serv/Most solo permite SERVICIO, REFACCIONES, MOSTRADOR y HOJALATERIA; Sub tipo venta solo NA, MANO OBRA, TOT y REFACCION. Se evalúan las filas con Venta ($) u órdenes distintas de 0; lo que Formato de datos lee de las fechas cuenta aunque la fila no tenga venta. El servidor vale 10 si todo cumple y 5 si algo falla.".to_string(),
        ..criterio_de_nulls(veredicto)
    }
}

/// Criterio «Formato de datos»: cubo → criterio → DMS → servidores → campos.
pub fn criterio_de_formato(veredicto: &crate::venta_autos::formato_datos::Veredicto) -> CriterioDelArchivo {
    CriterioDelArchivo {
        tiempo_ms: None,
        tiempo_de_evaluacion: None,
        criterio: "Formato de datos".to_string(),
        regla: "Solo se revisan los campos cuyo nombre contiene FECHA: deben traer una fecha AAAA-MM-DD o 1900-01-01. El servidor vale 10 si todos cumplen y 5 si alguno no.".to_string(),
        calificacion: Some(veredicto.calificacion),
        motivo: veredicto.motivo.clone(),
        dms: veredicto
            .dms
            .iter()
            .map(|dms| DmsDelArchivo {
                dms: dms.dms.clone(),
                calificacion: Some(dms.calificacion),
                servidores: dms
                    .servidores
                    .iter()
                    .map(|servidor| ServidorDelArchivo {
                        campos: Some(servidor.campos.clone()),
                        nota: Some(servidor.nota.clone()),
                        filas_evaluadas: Some(Some(servidor.filas_evaluadas)),
                        ..ServidorDelArchivo::basico(&servidor.servidor, servidor.calificacion)
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Criterio «Formato de datos» de Venta Servicio y Refacciones (mismo formato de salida que Venta Autos).
pub fn criterio_de_formato_de_servicio(
    veredicto: &crate::venta_servicio_refacciones::formato_datos::Veredicto,
) -> CriterioDelArchivo {
    CriterioDelArchivo {
        tiempo_ms: None,
        tiempo_de_evaluacion: None,
        criterio: "Formato de datos".to_string(),
        regla: "Solo se revisan los campos cuyo nombre contiene FECHA: deben traer una fecha válida AAAA-MM-DD o el valor por defecto 1900-01-01. Se leen sobre Venta ($) del mes. El servidor vale 10 si todos cumplen y 5 si alguno no.".to_string(),
        calificacion: Some(veredicto.calificacion),
        motivo: veredicto.motivo.clone(),
        dms: veredicto
            .dms
            .iter()
            .map(|dms| DmsDelArchivo {
                dms: dms.dms.clone(),
                calificacion: Some(dms.calificacion),
                servidores: dms
                    .servidores
                    .iter()
                    .map(|servidor| ServidorDelArchivo {
                        campos: Some(
                            servidor
                                .campos
                                .iter()
                                .map(|c| crate::venta_autos::formato_datos::CampoFormato {
                                    campo: c.campo.clone(),
                                    nombre: c.nombre.clone(),
                                    tipo: c.tipo.clone(),
                                    valores_incumplidos: c.valores_incumplidos,
                                    ejemplo_incumplido: c.ejemplo_incumplido.clone(),
                                    cumple: c.cumple,
                                    filas_evaluadas: c.filas_evaluadas,
                                })
                                .collect(),
                        ),
                        nota: Some(servidor.nota.clone()),
                        filas_evaluadas: Some(Some(servidor.filas_evaluadas)),
                        ..ServidorDelArchivo::basico(&servidor.servidor, servidor.calificacion)
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Criterio «Prefijos en claves» de Venta Servicio y Refacciones (tres vistas por servidor).
pub fn criterio_de_prefijos_de_servicio(veredicto: &crate::venta_autos::prefijos_claves::Veredicto) -> CriterioDelArchivo {
    CriterioDelArchivo {
        criterio: "Prefijos en dimensiones claves".to_string(),
        regla: "En tres vistas del mes (Clientes con Sub tipo MANO OBRA/REFACCION/TOT y SERVICIO; Refacción con Sub tipo REFACCION y SERVICIO; Refacción con Sub tipo REFACCION) toda clave debe traer prefijo antes del primer guion. El servidor vale 10 si las tres cumplen y 5 si alguna falla; la nota dice en cuál vista y qué claves.".to_string(),
        ..criterio_de_prefijos(veredicto)
    }
}

/// Criterio «Prefijos en dimensiones claves» de Inventario Refacciones: la regla de Venta Autos sobre la dimensión Refacción.
pub fn criterio_de_prefijos_de_refacciones(veredicto: &crate::venta_autos::prefijos_claves::Veredicto) -> CriterioDelArchivo {
    CriterioDelArchivo {
        criterio: "Prefijos en dimensiones claves".to_string(),
        regla: crate::inventario_refacciones::prefijos_claves::REGLA_TEXTO.to_string(),
        ..criterio_de_prefijos(veredicto)
    }
}

/// Criterio «Prefijos en claves de Clientes»: cubo → criterio → DMS → servidores, con la nota de cada servidor.
pub fn criterio_de_prefijos(veredicto: &crate::venta_autos::prefijos_claves::Veredicto) -> CriterioDelArchivo {
    CriterioDelArchivo {
        tiempo_ms: None,
        tiempo_de_evaluacion: None,
        criterio: "Prefijos en claves de Clientes".to_string(),
        regla: "Todos los clientes del mes de un servidor deben traer prefijo en su clave (antes del guion; en SUNROAD, después). Si uno no lo trae, el servidor vale 5.".to_string(),
        calificacion: veredicto.calificacion,
        motivo: veredicto.motivo.clone(),
        dms: veredicto
            .dms
            .iter()
            .map(|dms| DmsDelArchivo {
                dms: dms.dms.clone(),
                calificacion: dms.calificacion,
                servidores: dms
                    .servidores
                    .iter()
                    .map(|servidor| ServidorDelArchivo {
                        clientes_evaluados: Some(servidor.clientes_evaluados),
                        claves_sin_prefijo: Some(servidor.claves_sin_prefijo.clone()),
                        claves_evaluadas: Some(servidor.claves_evaluadas.clone()),
                        claves_con_advertencia: Some(servidor.claves_con_advertencia.clone()),
                        registros_na: Some(servidor.registros_na.clone()),
                        nota: Some(servidor.nota.clone()),
                        filas_evaluadas: Some(Some(servidor.filas_evaluadas)),
                        ..ServidorDelArchivo::con_nota(&servidor.servidor, servidor.calificacion)
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Escribe `<CLIENTE>.json` en `evaluaciones/venta autos/` y devuelve su ruta.
pub fn guardar(cliente: &str, archivo: &ArchivoDelCliente) -> Result<PathBuf, String> {
    guardar_en(&CARPETA_DE_SALIDA, cliente, archivo)
}

/// Carpeta de salida de Venta Servicio y Refacciones.
pub const CARPETA_DE_SERVICIO: [&str; 2] = ["evaluaciones", "venta servicio y refacciones"];

/// Carpeta de salida de Inventario Autos.
pub const CARPETA_DE_INVENTARIO_AUTOS: [&str; 2] = ["evaluaciones", "inventario autos"];

/// Carpeta de salida de Inventario Refacciones.
pub const CARPETA_DE_INVENTARIO_REFACCIONES: [&str; 2] = ["evaluaciones", "inventario refacciones"];
pub const CARPETA_DE_OBJETIVO_AUTOS: [&str; 2] = ["evaluaciones", "objetivos autos"];

/// Carpeta de salida de Venta vs inventario.
pub const CARPETA_DE_VENTA_VS_INVENTARIO: [&str; 2] = ["evaluaciones", "venta vs inventario"];

/// Carpeta de salida de Finanzas.
pub const CARPETA_DE_FINANZAS: [&str; 2] = ["evaluaciones", "finanzas"];

/// Carpeta de salida de CxC.
pub const CARPETA_DE_CXC: [&str; 2] = ["evaluaciones", "cxc"];

/// Carpeta de salida de Lealtad Predictivo.
pub const CARPETA_DE_LEALTAD_PREDICTIVO: [&str; 2] = ["evaluaciones", "lealtad predictivo"];

/// Carpeta de salida de Objetivos Servicio.
pub const CARPETA_DE_OBJETIVO_SERVICIO: [&str; 2] = ["evaluaciones", "objetivos servicio"];

/// Escribe `<CLIENTE>.json` en la carpeta indicada y devuelve su ruta.
pub fn guardar_en(carpeta: &[&str], cliente: &str, archivo: &ArchivoDelCliente) -> Result<PathBuf, String> {
    let _paso = crate::traza::paso("Cierre · escribir el JSON de resultado en disco");
    let carpeta: PathBuf = carpeta.iter().collect();
    fs::create_dir_all(&carpeta)
        .map_err(|error| format!("no se pudo crear '{}': {error}", carpeta.display()))?;

    let ruta = carpeta.join(format!("{cliente}.json"));
    let contenido = serde_json::to_string_pretty(archivo)
        .map_err(|error| format!("no se pudo serializar el resultado: {error}"))?;
    fs::write(&ruta, contenido)
        .map_err(|error| format!("no se pudo escribir '{}': {error}", ruta.display()))?;
    Ok(ruta)
}

#[cfg(test)]
mod pruebas_de_tiempo {
    use super::*;
    use std::time::Duration;

    #[test]
    fn el_tiempo_trae_segundos_y_hora_entre_parentesis() {
        assert_eq!(formato_de_tiempo(Duration::from_secs(0)), "0 s (00:00:00)");
        assert_eq!(formato_de_tiempo(Duration::from_secs(312)), "312 s (00:05:12)");
        assert_eq!(formato_de_tiempo(Duration::from_secs(3725)), "3725 s (01:02:05)");
    }
}

#[cfg(test)]
mod pruebas_de_calificaciones {
    use super::normalizar_calificaciones;

    #[test]
    fn quita_los_decimales_cero_de_las_calificaciones_de_las_notas() {
        assert_eq!(normalizar_calificaciones("El servidor X sacó 5.00 porque falla."), "El servidor X sacó 5 porque falla.");
        assert_eq!(normalizar_calificaciones("obtuvo 10.00 porque cumple."), "obtuvo 10 porque cumple.");
        assert_eq!(normalizar_calificaciones("sacó 8.50: ok"), "sacó 8.5: ok");
    }

    #[test]
    fn las_calificaciones_con_decimales_reales_no_cambian() {
        assert_eq!(normalizar_calificaciones("sacó 8.33 y luego 6.7"), "sacó 8.33 y luego 6.7");
    }

    #[test]
    fn el_punto_final_y_las_fechas_no_se_tocan() {
        assert_eq!(normalizar_calificaciones("El servidor X sacó 5."), "El servidor X sacó 5.");
        assert_eq!(normalizar_calificaciones("Al día 2026/12/15 y sacó 7."), "Al día 2026/12/15 y sacó 7.");
    }
}
