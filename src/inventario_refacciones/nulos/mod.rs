//! Criterio de nulos, NA o vacíos del cubo «Inventario Refacciones».
//!
//! Por cada servidor (Company), estas dimensiones no deben tener NULL, `*NA` ni vacíos: Compañía, Sucursal, Refacción,
//! Número de refacción y Marca sucursal. El texto «NA» (sin asterisco) es de homologación. Solo se evalúan los grupos con
//! existencia distinta de 0.
//!
//! Calificación todo o nada por servidor: 10 si todas cumplen; 5 si alguna falla. El DMS promedia a sus servidores y el
//! cubo a sus DMS. Refacción y Número de refacción tienen muchos valores, así que cada dimensión se lee por separado
//! (servidor + dimensión, ver `inventario_autos::nulos::leer_campo_con_indicador`) en lugar de combinarlas.

use std::collections::BTreeMap;

use crate::inventario_autos::nulos::{CampoAdicional, nulos_de};
use crate::venta_autos::nulls_na_vacios::Veredicto;

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Todo lo que usa la evaluación no debe tener NULL, *NA ni vacíos: Compañía, Sucursal, Refacción, Número de refacción, Marca sucursal y los campos de fecha (última venta, última compra, alta de la refacción). Las cuatro dimensiones y el número se revisan en las filas con existencia distinta de 0; lo que Formato de datos lee de las fechas y del número cuenta aunque la fila no tenga existencia. El servidor vale 10 si todo cumple y 5 si algo falla.";

/// Las dimensiones fijas del criterio: (slug canónico en Artus, nombre para mostrar). El número de refacción se resuelve
/// aparte con [`super::numero_de_refaccion`], porque su slug cambia según el cliente.
pub const DIMENSIONES: [(&str, &str); 4] = [
    ("companias", "Compañía"),
    ("sucursal", "Sucursal"),
    ("refaccion", "Refacción"),
    ("marca-sucursal", "Marca sucursal"),
];

/// Califica nulos, NA o vacíos de Inventario Refacciones. Cada campo trae sus valores por servidor con la existencia.
pub fn nulos(campos: &[CampoAdicional], dms_de: &BTreeMap<String, String>) -> Veredicto {
    nulos_de(&[], &[], campos, "Inventario Refacciones", dms_de)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::inventario_autos::nulos::FilaDeCampo;

    fn campo(nombre: &str, valores: &[(&str, Option<&str>)]) -> CampoAdicional {
        CampoAdicional {
            nombre: nombre.to_string(),
            filas: valores
                .iter()
                .map(|(servidor, valor)| FilaDeCampo {
                    servidor: Some(servidor.to_string()),
                    valor: valor.map(str::to_string),
                    unidades: 3.0,
                })
                .collect(),
        }
    }

    fn dms() -> BTreeMap<String, String> {
        BTreeMap::from([("A".to_string(), "X".to_string()), ("B".to_string(), "X".to_string())])
    }

    #[test]
    fn servidores_con_todo_lleno_valen_diez() {
        let campos = vec![
            campo("Compañía", &[("A", Some("Plasencia")), ("B", Some("Plasencia"))]),
            campo("Número de refacción", &[("A", Some("R-1")), ("A", Some("R-2")), ("B", Some("R-3"))]),
        ];
        let veredicto = nulos(&campos, &dms());
        assert_eq!(veredicto.calificacion, 10.0);
        assert!(veredicto.motivo.contains("2 dimensiones"), "{}", veredicto.motivo);
    }

    #[test]
    fn un_asterisco_na_o_un_vacio_en_refaccion_baja_solo_a_ese_servidor() {
        let campos = vec![
            campo("Refacción", &[("A", Some("Filtro")), ("B", Some("*NA"))]),
            campo("Número de refacción", &[("A", Some("R-1")), ("B", None)]),
        ];
        let veredicto = nulos(&campos, &dms());
        let por_servidor: BTreeMap<&str, f64> = veredicto
            .dms
            .iter()
            .flat_map(|dms| dms.servidores.iter())
            .map(|servidor| (servidor.servidor.as_str(), servidor.calificacion))
            .collect();
        assert_eq!(por_servidor["A"], 10.0);
        assert_eq!(por_servidor["B"], 5.0);
        assert_eq!(veredicto.calificacion, 7.5);
    }

    #[test]
    fn sin_filas_el_motivo_lo_dice() {
        let veredicto = nulos(&[], &dms());
        assert!(veredicto.motivo.contains("Inventario Refacciones"));
    }
}
