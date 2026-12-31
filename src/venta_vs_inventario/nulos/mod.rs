//! Nulls o *NA de «Venta vs inventario»: todas las dimensiones de texto del cubo (las mismas que revisa el Formato de datos)
//! no deben tener NULL, *NA ni vacíos. Todo o nada por servidor: 10 si todo cumple y 5 si algo falla; el DMS promedia a sus
//! servidores y el cubo a sus DMS. Se revisan las filas con unidades en inventario distintas de 0.

use std::collections::BTreeMap;

use crate::inventario_autos::nulos::{CampoAdicional, nulos_de};
use crate::venta_autos::nulls_na_vacios::Veredicto;

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Todas las dimensiones de texto del cubo (Compañía, Sucursal, Marca, Tipo de vehículo, Versión, VIN, Clientes, Vendedor, Tipo de venta, las del inventario y las demás que revisa el Formato de datos) no deben tener NULL, *NA ni vacíos. No cuentan el servidor ni las dimensiones de tiempo. Solo se evalúan las filas con unidades en inventario distintas de 0. El servidor vale 10 si todo cumple y 5 si algo falla.";

/// Califica nulos, *NA o vacíos de Venta vs inventario por servidor, DMS y cubo. `campos` son las dimensiones leídas.
pub fn nulos(campos: &[CampoAdicional], dms_de: &BTreeMap<String, String>) -> Veredicto {
    nulos_de(&[], &[], campos, "Venta vs inventario", dms_de)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::inventario_autos::nulos::FilaDeCampo;

    fn campo(nombre: &str, valor: Option<&str>) -> CampoAdicional {
        CampoAdicional {
            nombre: nombre.to_string(),
            filas: vec![FilaDeCampo { servidor: Some("A".to_string()), valor: valor.map(str::to_string), unidades: 1.0 }],
        }
    }

    fn dms() -> BTreeMap<String, String> {
        BTreeMap::from([("A".to_string(), "BPRO".to_string())])
    }

    #[test]
    fn todo_lleno_vale_diez_y_un_na_con_asterisco_baja_a_cinco() {
        let bien = vec![campo("VIN", Some("ABC123")), campo("Vendedor", Some("NA"))];
        assert_eq!(nulos(&bien, &dms()).calificacion, 10.0);
        let mal = vec![campo("VIN", Some("ABC123")), campo("Vendedor", Some("*NA"))];
        let veredicto = nulos(&mal, &dms());
        assert_eq!(veredicto.calificacion, 5.0);
        assert!(veredicto.dms[0].servidores[0].nota.contains("Vendedor"));
    }

    #[test]
    fn un_vacio_baja_a_cinco() {
        assert_eq!(nulos(&[campo("VIN", None)], &dms()).calificacion, 5.0);
    }
}
