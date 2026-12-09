//! Salida de la evaluación: un solo JSON por cliente con la forma
//! cliente → cubo → criterios → DMS → servidores → (detalle del criterio).
//! No envía nada a ningún backend.

use std::fs;
use std::path::PathBuf;

use chrono::NaiveDate;
use serde::Serialize;

use crate::calendario::formato_dia;
use crate::venta_autos::homologacion::{ItemDeHomologacion, Veredicto as VeredictoHomologacion};
use crate::venta_autos::informacion_actualizada::Veredicto as VeredictoInformacion;
use crate::venta_autos::informacion_duplicada::{GrupoDuplicado, Veredicto as VeredictoDuplicados};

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
                        servidor: servidor.servidor.clone(),
                        calificacion: servidor.calificacion,
                        ultimo_dia: servidor.ultimo_dia.map(formato_dia),
                        al_dia: Some(servidor.al_dia),
                        items: None,
                        grupos_evaluados: None,
                        duplicados: None,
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
                        servidor: servidor.servidor.clone(),
                        calificacion: servidor.calificacion,
                        ultimo_dia: None,
                        al_dia: None,
                        items: Some(servidor.items.clone()),
                        grupos_evaluados: None,
                        duplicados: None,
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
                        servidor: servidor.servidor.clone(),
                        calificacion: servidor.calificacion,
                        ultimo_dia: None,
                        al_dia: None,
                        items: None,
                        grupos_evaluados: Some(servidor.grupos_evaluados),
                        duplicados: Some(servidor.duplicados.clone()),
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
