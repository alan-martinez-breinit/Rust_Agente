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
    pub calificacion: f64,
    pub motivo: String,
    pub dms: Vec<DmsDelArchivo>,
}

#[derive(Serialize)]
pub struct DmsDelArchivo {
    pub dms: String,
    pub calificacion: f64,
    pub servidores: Vec<ServidorDelArchivo>,
}

/// Un servidor. Cada criterio llena solo los campos que le corresponden.
#[derive(Serialize)]
pub struct ServidorDelArchivo {
    pub servidor: String,
    pub calificacion: f64,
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
    /// `true` si el servidor del DMS no tuvo registros para este criterio en el mes: cuenta como 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sin_registros: Option<bool>,
}

impl ServidorDelArchivo {
    /// Servidor con solo servidor y calificación; cada criterio completa lo suyo.
    fn basico(servidor: &str, calificacion: f64) -> Self {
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
            sin_registros: None,
        }
    }
}

/// Un servidor del DMS que el criterio no trajo: no tuvo registros en el mes, así que cuenta como 0. En «Información actualizada» no tener
/// unidades en la ventana de revisión es estar atrasado.
pub fn servidor_sin_registros(servidor: &str, criterio: &str) -> ServidorDelArchivo {
    ServidorDelArchivo {
        al_dia: (criterio == "Información actualizada").then_some(false),
        sin_registros: Some(true),
        ..ServidorDelArchivo::basico(servidor, 0.0)
    }
}

/// Promedio con dos decimales, el mismo que usa cada criterio.
fn promedio_a_dos(valores: impl Iterator<Item = f64>) -> f64 {
    let valores: Vec<f64> = valores.collect();
    if valores.is_empty() {
        return 0.0;
    }
    ((valores.iter().sum::<f64>() / valores.len() as f64) * 100.0).round() / 100.0
}

/// Los servidores que el agente conoce para cada DMS (`universo`: DMS → servidores) y que un criterio no trajo cuentan como 0: se agregan con
/// calificación 0 (y, si el DMS no estaba en el criterio, el DMS con todos sus servidores). Después se recalcula cada DMS tocado (promedio de sus
/// servidores) y el criterio (promedio de sus DMS), y el motivo nombra a los servidores agregados. Un criterio de cubo, sin DMS, no cambia.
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
        let nombre_del_criterio = criterio.criterio.clone();
        let mut agregados: Vec<String> = Vec::new();
        let mut tocados: Vec<usize> = Vec::new();
        for (nombre_dms, servidores) in universo {
            let indice = match criterio.dms.iter().position(|dms| &dms.dms == nombre_dms) {
                Some(indice) => indice,
                None => {
                    criterio.dms.push(DmsDelArchivo {
                        dms: nombre_dms.clone(),
                        calificacion: 0.0,
                        servidores: Vec::new(),
                    });
                    criterio.dms.len() - 1
                }
            };
            let mut añadio = false;
            for servidor in servidores {
                if criterio.dms[indice].servidores.iter().any(|existente| &existente.servidor == servidor) {
                    continue;
                }
                criterio.dms[indice].servidores.push(servidor_sin_registros(servidor, &nombre_del_criterio));
                agregados.push(servidor.clone());
                añadio = true;
            }
            if añadio {
                tocados.push(indice);
            }
        }
        if agregados.is_empty() {
            continue;
        }
        total += agregados.len();
        for indice in tocados {
            let dms = &mut criterio.dms[indice];
            dms.calificacion = promedio_a_dos(dms.servidores.iter().map(|servidor| servidor.calificacion));
        }
        criterio.calificacion = promedio_a_dos(criterio.dms.iter().map(|dms| dms.calificacion));
        let previo = criterio.motivo.trim();
        let frase = format!("Sin registros en el mes (cuentan como 0): {}.", agregados.join(", "));
        criterio.motivo = if previo.is_empty() { frase } else { format!("{previo} {frase}") };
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
        DmsDelArchivo { dms: nombre.to_string(), calificacion, servidores }
    }

    fn criterio(nombre: &str, dms: Vec<DmsDelArchivo>) -> CriterioDelArchivo {
        CriterioDelArchivo { criterio: nombre.to_string(), calificacion: 0.0, motivo: "Motivo.".to_string(), dms }
    }

    fn universo(entradas: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        entradas
            .iter()
            .map(|(dms, servidores)| (dms.to_string(), servidores.iter().map(|s| s.to_string()).collect()))
            .collect()
    }

    #[test]
    fn un_servidor_sin_registros_cuenta_como_cero_y_recalcula_su_dms_y_el_criterio() {
        let mut criterios = vec![criterio("Homologación", vec![grupo("BPRO", 10.0, vec![servidor("A", 10.0), servidor("B", 10.0)])])];

        let agregados = completar_servidores_sin_registros(&mut criterios, &universo(&[("BPRO", &["A", "B", "C"])]));

        assert_eq!(agregados, 1);
        let bpro = &criterios[0].dms[0];
        assert_eq!(bpro.servidores.len(), 3);
        assert_eq!((bpro.servidores[2].servidor.as_str(), bpro.servidores[2].calificacion), ("C", 0.0));
        assert_eq!(bpro.servidores[2].sin_registros, Some(true));
        assert_eq!(bpro.calificacion, 6.67);
        assert_eq!(criterios[0].calificacion, 6.67);
        assert!(criterios[0].motivo.contains("Sin registros en el mes (cuentan como 0): C."));
    }

    #[test]
    fn un_dms_que_no_estaba_en_el_criterio_entra_con_todos_sus_servidores_en_cero() {
        let mut criterios = vec![criterio("Homologación", vec![grupo("BPRO", 10.0, vec![servidor("A", 10.0)])])];

        completar_servidores_sin_registros(&mut criterios, &universo(&[("BPRO", &["A"]), ("TXT", &["D"])]));

        let txt = criterios[0].dms.iter().find(|dms| dms.dms == "TXT").expect("el DMS TXT entra");
        assert_eq!((txt.calificacion, txt.servidores.len()), (0.0, 1));
        assert_eq!(criterios[0].calificacion, 5.0);
    }

    #[test]
    fn un_criterio_de_cubo_sin_dms_no_cambia() {
        let mut criterios = vec![criterio("Prefijos en claves de Clientes", vec![])];
        criterios[0].calificacion = 7.18;

        let agregados = completar_servidores_sin_registros(&mut criterios, &universo(&[("BPRO", &["A"])]));

        assert_eq!(agregados, 0);
        assert_eq!((criterios[0].calificacion, criterios[0].dms.len()), (7.18, 0));
    }

    #[test]
    fn sin_servidores_que_agregar_no_cambia_ninguna_cifra() {
        let mut criterios = vec![criterio("Nulls, NA o vacíos", vec![grupo("BPRO", 6.72, vec![servidor("A", 7.33), servidor("B", 6.1)])])];
        criterios[0].calificacion = 6.72;

        let agregados = completar_servidores_sin_registros(&mut criterios, &universo(&[("BPRO", &["A", "B"])]));

        assert_eq!(agregados, 0);
        assert_eq!((criterios[0].calificacion, criterios[0].dms[0].calificacion), (6.72, 6.72));
        assert_eq!(criterios[0].motivo, "Motivo.");
    }

    #[test]
    fn en_informacion_actualizada_el_servidor_sin_unidades_queda_atrasado() {
        let mut criterios = vec![criterio("Información actualizada", vec![grupo("BPRO", 10.0, vec![servidor("A", 10.0)])])];

        completar_servidores_sin_registros(&mut criterios, &universo(&[("BPRO", &["A", "C"])]));

        let nuevo = criterios[0].dms[0].servidores.iter().find(|s| s.servidor == "C").expect("C entra");
        assert_eq!((nuevo.calificacion, nuevo.al_dia), (0.0, Some(false)));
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

/// Criterio «Información actualizada»: cubo → criterio → DMS → servidores.
pub fn criterio_de_informacion(veredicto: &VeredictoInformacion) -> CriterioDelArchivo {
    CriterioDelArchivo {
        criterio: "Información actualizada".to_string(),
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
                        items: Some(servidor.items.clone()),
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
                        grupos_evaluados: Some(servidor.grupos_evaluados),
                        duplicados: Some(servidor.duplicados.clone()),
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
                        companias: Some(servidor.companias.clone()),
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
                        items: Some(servidor.items.clone()),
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
                        campos: Some(servidor.campos.clone()),
                        ..ServidorDelArchivo::basico(&servidor.servidor, servidor.calificacion)
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Criterio «Prefijos en claves de Clientes»: calificación del cubo; el detalle va en el motivo.
pub fn criterio_de_prefijos(veredicto: &crate::venta_autos::prefijos_claves::Veredicto) -> CriterioDelArchivo {
    CriterioDelArchivo {
        criterio: "Prefijos en claves de Clientes".to_string(),
        calificacion: veredicto.calificacion,
        motivo: veredicto.motivo.clone(),
        dms: Vec::new(),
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
