//! Criterio de prefijos en las claves de Clientes del cubo «Venta Autos».
//!
//! Una clave es válida si tiene un prefijo alfanumérico junto al guion:
//! - Para la mayoría de clientes, el prefijo va **antes** del primer guion:
//!   `S1-`, `123-`, `BDI-`, `STT-`, `S09-HYP-131910`. Lo que sigue no importa.
//! - SUNROAD escribe el prefijo **después** del guion (`507681-21`, `7156-19`):
//!   se lee lo que va después del último guion.
//!
//! Una clave está mal si no tiene guion (`29319`, `69397`) o si le falta el
//! prefijo del lado que corresponde (`-123` para el primer caso).
//!
//! Calificación proporcional del cubo: 10 × claves válidas / claves evaluadas.
//! El catálogo de Clientes no trae servidor ni DMS, así que el criterio no baja
//! a esos niveles.
//!
//! La regla es pura: recibe las claves ya leídas (ver [`datos`]).

pub mod datos;

use serde::Serialize;

/// Calificación máxima del criterio.
pub const CALIFICACION_MAXIMA: f64 = 10.0;
/// Cuántas claves no válidas se citan en el motivo.
const EJEMPLOS: usize = 10;
/// Clientes que escriben el prefijo después del guion.
const CLIENTES_PREFIJO_AL_FINAL: [&str; 1] = ["SUNROAD"];

/// Lado de la clave donde va el prefijo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Formato {
    /// Prefijo antes del primer guion.
    AlInicio,
    /// Prefijo después del último guion.
    AlFinal,
}

/// Formato de prefijo de un cliente. Por omisión, al inicio.
pub fn formato_de_cliente(identificador: &str) -> Formato {
    if CLIENTES_PREFIJO_AL_FINAL.iter().any(|c| c.eq_ignore_ascii_case(identificador)) {
        Formato::AlFinal
    } else {
        Formato::AlInicio
    }
}

/// Resultado del criterio para el cubo.
#[derive(Debug, Clone, Serialize)]
pub struct Veredicto {
    pub calificacion: f64,
    pub total: usize,
    pub validas: usize,
    pub invalidas: usize,
    pub ejemplos_invalidas: Vec<String>,
    pub motivo: String,
}

/// Califica las claves de Clientes por tener prefijo en el lado que corresponde.
pub fn prefijos(claves: &[String], formato: Formato) -> Veredicto {
    if claves.is_empty() {
        return Veredicto {
            calificacion: 0.0,
            total: 0,
            validas: 0,
            invalidas: 0,
            ejemplos_invalidas: Vec::new(),
            motivo: "Sin claves de Clientes en el catálogo.".to_string(),
        };
    }

    let no_validas: Vec<&String> = claves.iter().filter(|clave| !clave_valida(clave, formato)).collect();
    let total = claves.len();
    let invalidas = no_validas.len();
    let validas = total - invalidas;
    let calificacion = redondear_a_dos(CALIFICACION_MAXIMA * validas as f64 / total as f64);
    let ejemplos: Vec<String> = no_validas.iter().take(EJEMPLOS).map(|clave| clave.to_string()).collect();
    let lado = match formato {
        Formato::AlInicio => "antes del guion",
        Formato::AlFinal => "después del guion",
    };

    let motivo = if ejemplos.is_empty() {
        format!("{validas} de {total} claves de Clientes tienen prefijo {lado}.")
    } else {
        format!(
            "{invalidas} de {total} claves de Clientes no tienen prefijo {lado}. Ejemplos: {}.",
            ejemplos.join(", ")
        )
    };

    Veredicto {
        calificacion,
        total,
        validas,
        invalidas,
        ejemplos_invalidas: ejemplos,
        motivo,
    }
}

/// Válida según el formato: hay guion y el prefijo del lado correspondiente es
/// alfanumérico, sin espacios ni signos.
pub fn clave_valida(clave: &str, formato: Formato) -> bool {
    match formato {
        Formato::AlInicio => {
            let Some((prefijo, _)) = clave.split_once('-') else {
                return false;
            };
            es_prefijo(prefijo)
        }
        Formato::AlFinal => {
            let Some((base, prefijo)) = clave.rsplit_once('-') else {
                return false;
            };
            !base.is_empty() && es_prefijo(prefijo)
        }
    }
}

fn es_prefijo(texto: &str) -> bool {
    !texto.is_empty() && texto.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn redondear_a_dos(valor: f64) -> f64 {
    (valor * 100.0).round() / 100.0
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn claves(lista: &[&str]) -> Vec<String> {
        lista.iter().map(|c| c.to_string()).collect()
    }

    #[test]
    fn al_inicio_prefijo_numerico_o_de_texto_antes_del_guion_es_valido() {
        for clave in ["S1-", "S23-70891", "123-", "12-", "1-", "S09-HYP-131910", "BDI-106767", "STT-560459", "C015183-CT018739"] {
            assert!(clave_valida(clave, Formato::AlInicio), "debería ser válida: {clave}");
        }
    }

    #[test]
    fn al_inicio_sin_guion_o_sin_prefijo_no_es_valida() {
        for clave in ["29319", "00066232", "69397", "-123", "-", ""] {
            assert!(!clave_valida(clave, Formato::AlInicio), "debería no ser válida: {clave}");
        }
    }

    #[test]
    fn al_final_el_prefijo_va_despues_del_guion() {
        for clave in ["507681-21", "7156-19", "3301-23", "12-1"] {
            assert!(clave_valida(clave, Formato::AlFinal), "debería ser válida: {clave}");
        }
    }

    #[test]
    fn al_final_sin_guion_o_sin_prefijo_al_final_no_es_valida() {
        for clave in ["41965", "507681-", "-21", ""] {
            assert!(!clave_valida(clave, Formato::AlFinal), "debería no ser válida: {clave}");
        }
    }

    #[test]
    fn sunroad_usa_el_formato_al_final_y_los_demas_al_inicio() {
        assert_eq!(formato_de_cliente("SUNROAD"), Formato::AlFinal);
        assert_eq!(formato_de_cliente("sunroad"), Formato::AlFinal);
        assert_eq!(formato_de_cliente("CONTINENTAL"), Formato::AlInicio);
    }

    #[test]
    fn la_calificacion_es_proporcional_a_las_claves_validas() {
        // 3 de 4 válidas al inicio => 7.5.
        let veredicto = prefijos(&claves(&["S1-", "BDI-1", "123-", "29319"]), Formato::AlInicio);
        assert_eq!(veredicto.calificacion, 7.5);
        assert_eq!(veredicto.invalidas, 1);
    }

    #[test]
    fn el_motivo_cita_ejemplos_de_claves_no_validas() {
        let veredicto = prefijos(&claves(&["29319", "S1-"]), Formato::AlInicio);
        assert!(veredicto.motivo.contains("29319"));
        assert_eq!(veredicto.ejemplos_invalidas, vec!["29319".to_string()]);
    }

    #[test]
    fn sin_claves_vale_cero() {
        let veredicto = prefijos(&[], Formato::AlInicio);
        assert_eq!(veredicto.calificacion, 0.0);
        assert_eq!(veredicto.total, 0);
    }
}
