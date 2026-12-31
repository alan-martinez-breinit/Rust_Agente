//! Tipos y ayudantes del examen de homologación **por DMS** que usan Objetivos Servicio (`objetivo_servicios::homologacion`),
//! Lealtad Predictivo, CxC, Finanzas y Venta vs inventario.
//!
//! Objetivos Autos y Objetivos Servicio ya no usan este examen: su Homologación es por servidor (`objetivo_autos::reglas`).

use std::collections::BTreeMap;

use crate::backend::normalizar;

const SIN_DMS: &str = "(sin DMS)";
const VACIO: &str = "(vacío)";

/// Una pregunta del examen: lo que vale, lo que gana y el detalle de lo que falló.
#[derive(Debug, Clone)]
pub struct Pregunta {
    pub nombre: &'static str,
    pub valor: f64,
    pub ganado: f64,
    pub detalle: Vec<String>,
}

/// El examen de un DMS o de un servidor.
#[derive(Debug, Clone)]
pub struct Examen {
    pub calificacion: f64,
    pub filas: usize,
    pub preguntas: Vec<Pregunta>,
    pub motivo: String,
}

/// Un servidor con su examen sobre sus propias filas (solo informativo).
#[derive(Debug, Clone)]
pub struct ServidorObjetivo {
    pub servidor: String,
    pub examen: Option<Examen>,
}

/// Un DMS con su examen sobre todas sus filas y el detalle por servidor.
#[derive(Debug, Clone)]
pub struct DmsObjetivo {
    pub dms: String,
    pub examen: Option<Examen>,
    pub servidores: Vec<ServidorObjetivo>,
}

/// Resultado del criterio: el promedio de los DMS con nota (`None` si ninguno tiene nota).
#[derive(Debug, Clone)]
pub struct Veredicto {
    pub calificacion: Option<f64>,
    pub dms: Vec<DmsObjetivo>,
    pub motivo: String,
}

/// Lo que se muestra de un valor en el detalle: «(vacío)» si viene nulo o vacío.
pub fn mostrar(valor: Option<&str>) -> String {
    match valor.map(str::trim) {
        None => VACIO.to_string(),
        Some("") => VACIO.to_string(),
        Some(texto) => texto.to_string(),
    }
}

/// El DMS de un servidor, comparando nombres sin mayúsculas, acentos ni signos.
pub fn dms_de_servidor(dms_de: &BTreeMap<String, String>, servidor: &str) -> String {
    let buscado = normalizar(servidor);
    dms_de
        .iter()
        .find(|(nombre, _)| normalizar(nombre) == buscado)
        .map(|(_, dms)| dms.clone())
        .unwrap_or_else(|| SIN_DMS.to_string())
}

/// Promedio redondeado a dos decimales.
pub fn promedio(valores: &[f64]) -> f64 {
    let suma: f64 = valores.iter().sum();
    ((suma / valores.len() as f64) * 100.0).round() / 100.0
}
