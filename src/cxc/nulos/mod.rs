//! Criterio «Nulls o *NA» del cubo «CxC» (skill `CxC/3-nulls-o-na`).
//!
//! La skill pide 6 dimensiones sin NULL ni *NA: Compañía, Sucursal, Área de Negocio, Cliente, **Rango Antigüedad** (la que
//! este cubo agrega a la regla de siempre) y Marca Sucursal. Como el criterio abarca **todo lo que se usa en la
//! evaluación** y el Formateo de datos revisa todas las dimensiones del cubo (dejando el `*NA` a este criterio), aquí se
//! revisan todas menos el servidor y las de tiempo. Una dimensión que el cubo del cliente no trae (Plasencia II no trae
//! Área de Negocio) no se revisa.
//!
//! Se leen una sola vez, junto con las del Formateo de datos (`formateo_default`). Cada una cuenta como una dimensión más del servidor y no debe traer nulo, vacío, «NULL» ni `*NA`; el «NA» sin
//! asterisco no es de este criterio. Todo o nada por servidor: 10 si todas cumplen y 5 si alguna falla; el DMS promedia a
//! sus servidores y el cubo a sus DMS. Reutiliza la calificación de Inventario Autos (`inventario_autos::nulos`).

use std::collections::BTreeMap;

use crate::inventario_autos::nulos::{CampoAdicional, nulos_de};
use crate::venta_autos::nulls_na_vacios::Veredicto;

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Ninguna dimensión del cubo que usa la evaluación debe tener NULL, *NA ni vacíos: todas menos el servidor y las de tiempo (entre ellas Compañía, Sucursal, Área de Negocio, Cliente, Rango Antigüedad, Marca Sucursal, Folio, Fecha y Fecha Venc). El servidor vale 10 si todo cumple y 5 si algo falla.";

/// Califica nulos, *NA o vacíos de CxC por servidor, DMS y cubo. `campos` son las dimensiones leídas: todas las del cubo
/// menos el servidor y las de tiempo, que son las que usan los demás criterios, y todas cuentan.
pub fn nulos(campos: &[CampoAdicional], dms_de: &BTreeMap<String, String>) -> Veredicto {
    nulos_de(&[], &[], campos, "CxC", dms_de)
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
    fn un_nulo_en_rango_antiguedad_baja_el_servidor_a_cinco() {
        let bien = vec![campo("Compañía", Some("Plasencia")), campo("Rango Antiguedad", Some("00-30 Dias"))];
        assert_eq!(nulos(&bien, &dms()).calificacion, 10.0);

        let mal = vec![campo("Compañía", Some("Plasencia")), campo("Rango Antiguedad", None)];
        let veredicto = nulos(&mal, &dms());
        assert_eq!(veredicto.calificacion, 5.0);
        assert!(veredicto.dms[0].servidores[0].nota.contains("Rango Antiguedad"), "{}", veredicto.dms[0].servidores[0].nota);
    }

    #[test]
    fn cualquier_dimension_que_usa_la_evaluacion_cuenta() {
        // El Formateo de datos revisa todas las dimensiones y deja el *NA a este criterio.
        let campos = vec![campo("Compañía", Some("Plasencia")), campo("Telefono", Some("*NA"))];
        let veredicto = nulos(&campos, &dms());
        assert_eq!(veredicto.calificacion, 5.0);
        assert!(veredicto.dms[0].servidores[0].nota.contains("Telefono"));
    }
}
