//! Salida de la evaluación: un archivo JSON por cliente en
//! `evaluaciones/venta autos/informacion actualizada/`. No envía nada a ningún backend.

use std::fs;
use std::path::PathBuf;

use chrono::NaiveDate;
use serde::Serialize;

use crate::calendario::formato_dia;
use crate::venta_autos::informacion_actualizada::Veredicto;

/// Carpeta de salida, relativa al directorio de trabajo.
const CARPETA_DE_SALIDA: [&str; 3] = ["evaluaciones", "venta autos", "informacion actualizada"];

/// Resultado del criterio para un cliente, tal como se escribe en el JSON.
#[derive(Serialize)]
pub struct ResultadoDelCliente {
    pub cliente: String,
    pub cubo: String,
    pub criterio: String,
    pub dia_evaluado: String,
    pub fecha_esperada: String,
    pub calificacion: f64,
    pub motivo: String,
    pub dms: Vec<DmsDelResultado>,
}

#[derive(Serialize)]
pub struct DmsDelResultado {
    pub dms: String,
    pub calificacion: f64,
    pub servidores: Vec<ServidorDelResultado>,
}

#[derive(Serialize)]
pub struct ServidorDelResultado {
    pub servidor: String,
    pub ultimo_dia: Option<String>,
    pub al_dia: bool,
    pub calificacion: f64,
}

/// Convierte el veredicto de la rúbrica en el resultado que se guarda.
pub fn desde_veredicto(
    cliente: &str,
    hoy: NaiveDate,
    fecha_esperada: NaiveDate,
    veredicto: &Veredicto,
) -> ResultadoDelCliente {
    ResultadoDelCliente {
        cliente: cliente.to_string(),
        cubo: "Venta Autos".to_string(),
        criterio: "Información actualizada".to_string(),
        dia_evaluado: formato_dia(hoy),
        fecha_esperada: formato_dia(fecha_esperada),
        calificacion: veredicto.calificacion,
        motivo: veredicto.motivo.clone(),
        dms: veredicto
            .dms
            .iter()
            .map(|dms| DmsDelResultado {
                dms: dms.dms.clone(),
                calificacion: dms.calificacion,
                servidores: dms
                    .servidores
                    .iter()
                    .map(|servidor| ServidorDelResultado {
                        servidor: servidor.servidor.clone(),
                        ultimo_dia: servidor.ultimo_dia.map(formato_dia),
                        al_dia: servidor.al_dia,
                        calificacion: servidor.calificacion,
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Escribe `<CLIENTE>.json` en la carpeta de salida y devuelve su ruta.
pub fn guardar(cliente: &str, resultado: &ResultadoDelCliente) -> Result<PathBuf, String> {
    let carpeta: PathBuf = CARPETA_DE_SALIDA.iter().collect();
    fs::create_dir_all(&carpeta)
        .map_err(|error| format!("no se pudo crear '{}': {error}", carpeta.display()))?;

    let ruta = carpeta.join(format!("{cliente}.json"));
    let contenido = serde_json::to_string_pretty(resultado)
        .map_err(|error| format!("no se pudo serializar el resultado: {error}"))?;
    fs::write(&ruta, contenido)
        .map_err(|error| format!("no se pudo escribir '{}': {error}", ruta.display()))?;
    Ok(ruta)
}
