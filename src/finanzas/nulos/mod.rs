//! Criterio «Nulls o *NA» del cubo «Finanzas» (skill `Finanzas/4-nulls-o-na`).
//!
//! La skill pide 11 dimensiones sin NULL ni *NA: Compañía, Sucursal, Marca Sucursal, Agrupador Nivel 1 a 4, Rubro, Rubro
//! Global, Reporte y Área de Negocio (lo que el usuario llamó «agrupado nivel del 1 al 4, rubro, rubro global, reporte, área
//! de negocio»). Como el criterio abarca **todo lo que se usa en la evaluación** y el Formato de datos revisa todas las
//! dimensiones del cubo (dejando el `*NA` a este criterio), aquí se revisan todas menos el servidor y las de tiempo. Una
//! dimensión que el cubo del cliente no trae no se revisa.
//!
//! Se leen una sola vez, junto con las del Formato de datos (`formateo_default`), con el Saldo Final distinto de 0 del mes
//! revisado. Ninguna debe traer nulo, vacío, «NULL» ni `*NA`; el «NA» sin
//! asterisco no es de este criterio (las cuentas con Reporte «NA» las revisa «Cuentas por mapear»). Todo o nada por
//! servidor: 10 si todas cumplen y 5 si alguna falla; el DMS promedia a sus servidores y el cubo a sus DMS.

use std::collections::BTreeMap;

use crate::inventario_autos::nulos::{CampoAdicional, nulos_de};
use crate::venta_autos::nulls_na_vacios::Veredicto;

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Ninguna dimensión del cubo que usa la evaluación debe tener NULL, *NA ni vacíos: todas menos el servidor y las de tiempo (entre ellas Compañía, Sucursal, Marca Sucursal, Agrupador Nivel 1 a 4, Rubro, Rubro Global, Reporte, Área de Negocio y Cuenta Contable con sus Niveles). Se revisan las filas del mes más reciente con Saldo Final distinto de 0. El servidor vale 10 si todo cumple y 5 si algo falla.";

/// Califica nulos, *NA o vacíos de Finanzas por servidor, DMS y cubo. `campos` son las dimensiones leídas: todas las del cubo
/// menos el servidor y las de tiempo, que son las que usan los demás criterios, y todas cuentan.
pub fn nulos(campos: &[CampoAdicional], dms_de: &BTreeMap<String, String>) -> Veredicto {
    nulos_de(&[], &[], campos, "Finanzas", dms_de)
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
    fn un_nulo_en_un_agrupador_baja_el_servidor_a_cinco() {
        let bien = vec![campo("Compañía", Some("Plasencia")), campo("Agrupador Nivel 2", Some("Efectivo"))];
        assert_eq!(nulos(&bien, &dms()).calificacion, 10.0);
        let mal = vec![campo("Compañía", Some("Plasencia")), campo("Agrupador Nivel 2", Some("*NA"))];
        let veredicto = nulos(&mal, &dms());
        assert_eq!(veredicto.calificacion, 5.0);
        assert!(veredicto.dms[0].servidores[0].nota.contains("Agrupador Nivel 2"));
    }

    #[test]
    fn cualquier_dimension_que_usa_la_evaluacion_cuenta_y_el_na_sin_asterisco_no() {
        assert_eq!(nulos(&[campo("Gasto", Some("*NA"))], &dms()).calificacion, 5.0);
        assert_eq!(nulos(&[campo("Reporte", Some("NA"))], &dms()).calificacion, 10.0);
    }
}
