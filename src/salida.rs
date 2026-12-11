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

/// Carpeta de salida, relativa al directorio de trabajo.
const CARPETA_DE_SALIDA: [&str; 2] = ["evaluaciones", "venta autos"];

#[derive(Serialize)]
pub struct ArchivoDelCliente {
    pub cliente: String,
    pub cubo: CuboDelArchivo,
}

#[derive(Serialize)]
pub struct CuboDelArchivo {
    pub nombre: String,
    pub dia_evaluado: String,
    pub fecha_esperada: String,
    pub criterios: Vec<CriterioDelArchivo>,
}

#[derive(Serialize)]
pub struct CriterioDelArchivo {
    pub criterio: String,
    /// `None` (sin nota) si ningún DMS del criterio tiene nota, p. ej. prefijos sin clientes que evaluar.
    pub calificacion: Option<f64>,
    pub motivo: String,
    /// La regla que se aplicó, en una frase (p. ej. «Cada dimensión debe tener 0 filas con NA.»).
    pub regla: String,
    pub dms: Vec<DmsDelArchivo>,
}

#[derive(Serialize)]
pub struct DmsDelArchivo {
    pub dms: String,
    /// `None` si ningún servidor del DMS tiene nota en el criterio.
    pub calificacion: Option<f64>,
    pub servidores: Vec<ServidorDelArchivo>,
}

/// Un servidor. Cada criterio llena solo los campos que le corresponden.
#[derive(Serialize)]
pub struct ServidorDelArchivo {
    pub servidor: String,
    /// `None` si el servidor no tuvo datos para el criterio: no se califica y no cuenta en el promedio del DMS.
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
    /// Por qué el servidor sacó esa calificación (la dicen los criterios que la explican por servidor).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nota: Option<String>,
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
            campos: None,
            clientes_evaluados: None,
            claves_sin_prefijo: None,
            claves_evaluadas: None,
            claves_con_advertencia: None,
            registros_na: None,
            nota: None,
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
                if criterio.dms[indice].servidores.iter().any(|existente| &existente.servidor == servidor) {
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
        if let Some(criterio_nuevo) = promedio_de_notas(criterio.dms.iter().map(|dms| dms.calificacion)) {
            criterio.calificacion = Some(criterio_nuevo);
        }
    }
    total
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn servidor(nombre: &str, calificacion: f64) -> ServidorDelArchivo {
        ServidorDelArchivo::basico(nombre, calificacion)
    }

    fn grupo(nombre: &str, calificacion: f64, servidores: Vec<ServidorDelArchivo>) -> DmsDelArchivo {
        DmsDelArchivo { dms: nombre.to_string(), calificacion: Some(calificacion), servidores }
    }

    fn criterio(nombre: &str, dms: Vec<DmsDelArchivo>) -> CriterioDelArchivo {
        CriterioDelArchivo { criterio: nombre.to_string(), calificacion: Some(0.0), motivo: "Motivo.".to_string(), regla: "Regla de prueba.".to_string(), dms }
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
        assert!(json["regla"].as_str().expect("regla").starts_with("Un servidor vale 10"));
    }
}

/// Arma el bloque del cubo con sus criterios.
pub fn cubo(
    nombre: &str,
    hoy: NaiveDate,
    fecha_esperada: NaiveDate,
    criterios: Vec<CriterioDelArchivo>,
) -> CuboDelArchivo {
    CuboDelArchivo {
        nombre: nombre.to_string(),
        dia_evaluado: formato_dia(hoy),
        fecha_esperada: formato_dia(fecha_esperada),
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
        criterio: "Información actualizada".to_string(),
        regla: "Un servidor vale 10 si su último día con unidades llega al día hábil anterior o después; si no llega, vale 5.".to_string(),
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
                        ultimo_dia: servidor.ultimo_dia.map(formato_dia),
                        al_dia: Some(servidor.al_dia),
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
        criterio: "Información negativa o positiva".to_string(),
        regla: "La cancelación máxima por compañía es 10 % de sus unidades netas. El servidor vale 10 si todas las compañías cumplen y 5 si alguna no.".to_string(),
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
        criterio: "Nulls, NA o vacíos".to_string(),
        regla: "Cada dimensión debe tener 0 filas con nulo, vacío, «NULL» o *NA; Nuevo/usado solo «AUTOS NUEVOS» o «AUTOS USADOS». Solo se evalúan las filas con unidades distintas de 0. El servidor vale 10 si todo cumple y 5 si algo falla.".to_string(),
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

/// Criterio «Formato de datos»: cubo → criterio → DMS → servidores → campos.
pub fn criterio_de_formato(veredicto: &crate::venta_autos::formato_datos::Veredicto) -> CriterioDelArchivo {
    CriterioDelArchivo {
        criterio: "Formato de datos".to_string(),
        regla: "Los campos FECHA deben traer una fecha AAAA-MM-DD o 1900-01-01; los demás no deben traer nulos, vacíos ni *NA. El servidor vale 10 si todo cumple y 5 si algo falla.".to_string(),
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

/// Criterio «Prefijos en claves de Clientes»: cubo → criterio → DMS → servidores, con la nota de cada servidor.
pub fn criterio_de_prefijos(veredicto: &crate::venta_autos::prefijos_claves::Veredicto) -> CriterioDelArchivo {
    CriterioDelArchivo {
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
    let carpeta: PathBuf = CARPETA_DE_SALIDA.iter().collect();
    fs::create_dir_all(&carpeta)
        .map_err(|error| format!("no se pudo crear '{}': {error}", carpeta.display()))?;

    let ruta = carpeta.join(format!("{cliente}.json"));
    let contenido = serde_json::to_string_pretty(archivo)
        .map_err(|error| format!("no se pudo serializar el resultado: {error}"))?;
    fs::write(&ruta, contenido)
        .map_err(|error| format!("no se pudo escribir '{}': {error}", ruta.display()))?;
    Ok(ruta)
}
