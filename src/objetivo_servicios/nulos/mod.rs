//! Criterio «Nulls o *NA» del cubo «Objetivos Servicio».
//!
//! Igual que en Objetivos Autos (`objetivo_autos::nulos`): la skill del cubo pide 5 dimensiones sin NULL ni *NA
//! (Compañía, Sucursal, Tipo Venta Serv/Mostrador, Sub Tipo Venta y Marca Sucursal), pero este criterio revisa **todas las
//! dimensiones que usan los criterios del cubo**: esas cinco y las demás dimensiones de texto que revisa el Formateo de
//! datos (Asesor, Clase Tipo Orden, Ciudad Sucursal, Director Marca, Tipo Agencia, Orden Sucursal). Quedan fuera el
//! servidor y las dimensiones de tiempo (Día, Calendarios, Semana, Mes, Trimestre, Año y los nombres de mes).
//!
//! Cada dimensión se lee de una en una (servidor + dimensión, indicador `obj-vta-al-dia`) y cuenta como una dimensión
//! más del servidor. Ninguna debe traer nulo, vacío, «NULL» ni `*NA`; el «NA» sin asterisco no es de este criterio.
//!
//! Calificación todo o nada por servidor: 10 si todas sus dimensiones cumplen; 5 si alguna falla. El DMS promedia a sus
//! servidores y el cubo a sus DMS. Reutiliza la calificación de Inventario Autos (`inventario_autos::nulos`).

use std::collections::BTreeMap;

use crate::inventario_autos::nulos::{CampoAdicional, nulos_de};
use crate::venta_autos::nulls_na_vacios::Veredicto;

pub use crate::objetivo_autos::nulos::dimensiones_a_revisar;

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Todas las dimensiones que usan los criterios de Objetivos Servicio no deben tener NULL, *NA ni vacíos: Compañía, Sucursal, Tipo Venta Serv/Mostrador, Sub Tipo Venta, Marca Sucursal y las demás dimensiones de texto del cubo que revisa el Formateo de datos. No cuentan el servidor ni las dimensiones de tiempo. El servidor vale 10 si todo cumple y 5 si algo falla.";

/// Califica nulos, *NA o vacíos de Objetivos Servicio por servidor, DMS y cubo. `campos` son las dimensiones leídas.
pub fn nulos(campos: &[CampoAdicional], dms_de: &BTreeMap<String, String>) -> Veredicto {
    nulos_de(&[], &[], campos, "Objetivos Servicio", dms_de)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::inventario_autos::nulos::FilaDeCampo;

    fn par(slug: &str, nombre: &str) -> (String, String) {
        (slug.to_string(), nombre.to_string())
    }

    fn campo(nombre: &str, servidor: &str, valor: Option<&str>) -> CampoAdicional {
        CampoAdicional {
            nombre: nombre.to_string(),
            filas: vec![FilaDeCampo { servidor: Some(servidor.to_string()), valor: valor.map(str::to_string), unidades: 1.0 }],
        }
    }

    fn dms() -> BTreeMap<String, String> {
        BTreeMap::from([("A".to_string(), "BPRO".to_string())])
    }

    #[test]
    fn se_revisan_todas_menos_el_servidor_y_el_tiempo_incluido_el_tipo_venta_serv_most() {
        let nombres = vec![
            par("dia", "Día"),
            par("calendario-4-4-5", "Calendario 4-4-5"),
            par("calendario-5-4-4", "Calendario 5-4-4"),
            par("semana", "Semana"),
            par("mes", "Mes"),
            par("trimestre", "Trimestre"),
            par("ano", "Año"),
            par("compania", "Compania"),
            par("sucursal", "Sucursal"),
            par("servidor", "Servidor"),
            par("tipo-venta-serv-most", "Tipo Venta Serv/Most"),
            par("sub-tipo-venta", "Sub Tipo Venta"),
            par("nombre-mes", "Nombre Mes"),
            par("marca-sucursal", "Marca Sucursal"),
        ];
        let revisadas = dimensiones_a_revisar(&nombres, "servidor");
        let slugs: Vec<&str> = revisadas.iter().map(|(slug, _)| slug.as_str()).collect();
        assert_eq!(slugs, vec!["compania", "sucursal", "tipo-venta-serv-most", "sub-tipo-venta", "marca-sucursal"]);
    }

    #[test]
    fn todas_llenas_valen_diez_y_un_star_na_baja_a_cinco() {
        let bien = vec![campo("Compañía", "A", Some("Plasencia")), campo("Asesor", "A", Some("NA"))];
        assert_eq!(nulos(&bien, &dms()).calificacion, 10.0);

        let mal = vec![campo("Tipo Venta Serv/Most", "A", Some("*NA"))];
        let veredicto = nulos(&mal, &dms());
        assert_eq!(veredicto.calificacion, 5.0);
        assert!(veredicto.dms[0].servidores[0].nota.contains("Tipo Venta Serv/Most"), "{}", veredicto.dms[0].servidores[0].nota);
    }
}
