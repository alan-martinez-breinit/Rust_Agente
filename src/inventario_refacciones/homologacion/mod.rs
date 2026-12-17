//! Criterio de homologación del cubo «Inventario Refacciones».
//!
//! Por cada servidor (Company), en las filas con existencia distinta de 0, **Compañía** (`companias`; el cubo la llama
//! «compania» o «razon-social» según el cliente) y **Sucursal** (`sucursal`) deben estar llenas, con sus subatributos: un
//! valor vacío, nulo, «(vacío)», «NULL» o «NA» no cumple.
//!
//! Calificación todo o nada por servidor: 10 si las dos cumplen; 5 si alguna falla. El DMS promedia a sus servidores y
//! el cubo a sus DMS. Es la misma regla de «Llena» de Inventario Autos
//! (`crate::inventario_autos::homologacion`); aquí solo cambian las dimensiones y el indicador, que en este cubo se
//! llama `existencia`.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use reqwest::Client;

use crate::artus::INDICADOR_DE_EXISTENCIA_DE_REFACCIONES;
use crate::inventario_autos::homologacion::{Regla, filas_con_indicador, homologacion_de};
use crate::venta_autos::homologacion::Veredicto;

/// Dimensiones del criterio: (slug canónico en Artus, nombre para mostrar, regla).
pub const DIMENSIONES: [(&str, &str, Regla); 2] =
    [("companias", "Compañía", Regla::Llena), ("sucursal", "Sucursal", Regla::Llena)];

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Compañía y Sucursal deben estar llenas, con sus subatributos (sin vacío, nulo ni NA). Solo se evalúan las filas con existencia distinta de 0. El servidor vale 10 si las dos cumplen y 5 si alguna falla.";

/// Filas del cubo con existencia distinta de 0: el servidor, las dimensiones pedidas en orden y, al final, la existencia.
/// Devuelve también si la lectura quedó completa.
pub async fn filas(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimensiones: &[&str],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<Vec<Option<String>>>, bool), String> {
    filas_con_indicador(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        INDICADOR_DE_EXISTENCIA_DE_REFACCIONES,
        dimensiones,
        desde,
        hasta,
    )
    .await
}

/// Califica la homologación de Inventario Refacciones por servidor, DMS y cubo. Cada fila trae primero el servidor, luego
/// Compañía y Sucursal y al final la existencia. `dms_de` lleva servidor → DMS.
pub fn homologacion(filas: &[Vec<Option<String>>], dms_de: &BTreeMap<String, String>) -> Veredicto {
    homologacion_de(filas, &DIMENSIONES, "Inventario Refacciones", dms_de)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn fila(servidor: &str, compania: Option<&str>, sucursal: Option<&str>, existencia: &str) -> Vec<Option<String>> {
        vec![
            Some(servidor.to_string()),
            compania.map(str::to_string),
            sucursal.map(str::to_string),
            Some(existencia.to_string()),
        ]
    }

    fn dms() -> BTreeMap<String, String> {
        BTreeMap::from([("A".to_string(), "BPRO".to_string()), ("B".to_string(), "BPRO".to_string())])
    }

    #[test]
    fn compania_y_sucursal_llenas_valen_diez() {
        let filas = vec![fila("A", Some("Plasencia SA"), Some("Matriz"), "5")];
        let veredicto = homologacion(&filas, &dms());
        assert_eq!(veredicto.dms[0].servidores[0].calificacion, 10.0);
        assert_eq!(veredicto.calificacion, 10.0);
        assert!(veredicto.motivo.contains("2 dimensiones"), "{}", veredicto.motivo);
    }

    #[test]
    fn una_compania_vacia_o_con_na_baja_al_servidor_a_cinco() {
        let filas = vec![
            fila("A", None, Some("Matriz"), "5"),
            fila("B", Some("NA"), Some("Matriz"), "2"),
        ];
        let veredicto = homologacion(&filas, &dms());
        let calificaciones: Vec<f64> = veredicto.dms[0].servidores.iter().map(|s| s.calificacion).collect();
        assert_eq!(calificaciones, vec![5.0, 5.0]);
    }

    #[test]
    fn una_sucursal_con_valor_null_o_vacio_no_cumple() {
        let filas = vec![fila("A", Some("Plasencia SA"), Some("NULL"), "1"), fila("B", Some("Plasencia SA"), Some("(vacío)"), "1")];
        let veredicto = homologacion(&filas, &dms());
        assert!(veredicto.dms[0].servidores.iter().all(|s| s.calificacion == 5.0));
    }

    #[test]
    fn sin_filas_con_existencia_el_motivo_lo_dice() {
        let veredicto = homologacion(&[], &dms());
        assert!(veredicto.motivo.contains("Inventario Refacciones"));
    }
}
