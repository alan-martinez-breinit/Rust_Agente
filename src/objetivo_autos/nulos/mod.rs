//! Criterio «Nulls o *NA» del cubo «Objetivos Autos».
//!
//! La skill del cubo pide 4 dimensiones sin NULL ni *NA (Compañía, Sucursal, Nuevo / Usado y Marca Sucursal), pero este
//! criterio revisa **todas las dimensiones que usan los criterios del cubo**, igual que en Inventario Autos: además de
//! esas cuatro, Tipo de venta (Homologación y Formato de datos) y cada una de las «demás dimensiones» que revisa el
//! Formateo de datos (Tipo de vehículo, Vendedor, Fuente venta, Ciudad sucursal, Director marca, Tipo agencia, Orden
//! sucursal…). Quedan fuera el servidor y las dimensiones de tiempo (Día, Mes, Año y sus nombres), que no son de texto.
//!
//! Cada dimensión se lee de una en una (servidor + dimensión, indicador `obj-vta-uds-al-dia`) y cuenta como una dimensión
//! más del servidor. Ninguna debe traer nulo, vacío, «NULL» ni `*NA`; el «NA» sin asterisco no es de este criterio.
//!
//! Calificación todo o nada por servidor: 10 si todas sus dimensiones cumplen; 5 si alguna falla. El DMS promedia a sus
//! servidores y el cubo a sus DMS. Reutiliza la calificación de Inventario Autos (`inventario_autos::nulos`).

use std::collections::BTreeMap;

use crate::inventario_autos::nulos::{CampoAdicional, nulos_de};
use crate::venta_autos::nulls_na_vacios::Veredicto;

/// Dimensiones de tiempo de los cubos de objetivos: no se revisan. Objetivos Servicio trae además los calendarios, la
/// semana y el trimestre.
const DIMENSIONES_DE_TIEMPO: [&str; 9] = [
    "dia",
    "mes",
    "ano",
    "nombre-mes",
    "nombre-largo-mes",
    "calendario-4-4-5",
    "calendario-5-4-4",
    "semana",
    "trimestre",
];

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Todas las dimensiones que usan los criterios de Objetivos Autos no deben tener NULL, *NA ni vacíos: Compañía, Sucursal, Nuevo / Usado, Marca Sucursal, Tipo de venta y las demás dimensiones de texto del cubo que revisa el Formateo de datos. No cuentan el servidor ni las dimensiones de tiempo. No se excluye ninguna fila (tampoco Intercambio). El servidor vale 10 si todo cumple y 5 si algo falla.";

/// Las dimensiones que se revisan: todas las del cubo menos el servidor y las de tiempo, en el orden del esquema. Cada una
/// es (slug, nombre).
pub fn dimensiones_a_revisar(nombres: &[(String, String)], dimension_de_servidor: &str) -> Vec<(String, String)> {
    nombres
        .iter()
        .filter(|(slug, _)| slug != dimension_de_servidor && !DIMENSIONES_DE_TIEMPO.contains(&slug.as_str()))
        .cloned()
        .collect()
}

/// Califica nulos, *NA o vacíos de Objetivos Autos por servidor, DMS y cubo. `campos` son las dimensiones leídas.
pub fn nulos(campos: &[CampoAdicional], dms_de: &BTreeMap<String, String>) -> Veredicto {
    nulos_de(&[], &[], campos, "Objetivos Autos", dms_de)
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
            filas: vec![FilaDeCampo {
                servidor: Some(servidor.to_string()),
                valor: valor.map(str::to_string),
                unidades: 1.0,
            }],
        }
    }

    fn dms() -> BTreeMap<String, String> {
        BTreeMap::from([("A".to_string(), "BPRO".to_string())])
    }

    #[test]
    fn se_revisan_todas_menos_el_servidor_y_el_tiempo() {
        let nombres = vec![
            par("dia", "Día"),
            par("mes", "Mes"),
            par("ano", "Año"),
            par("servidor", "Servidor"),
            par("compania", "Compania"),
            par("tipo-de-venta", "Tipo de Venta"),
            par("vendedor", "Vendedor"),
            par("nombre-mes", "Nombre Mes"),
        ];
        let revisadas = dimensiones_a_revisar(&nombres, "servidor");
        let slugs: Vec<&str> = revisadas.iter().map(|(slug, _)| slug.as_str()).collect();
        assert_eq!(slugs, vec!["compania", "tipo-de-venta", "vendedor"]);
    }

    #[test]
    fn todas_llenas_valen_diez_y_un_star_na_baja_a_cinco() {
        let bien = vec![campo("Compañía", "A", Some("Plasencia")), campo("Vendedor", "A", Some("NA"))];
        assert_eq!(nulos(&bien, &dms()).calificacion, 10.0);

        let mal = vec![campo("Compañía", "A", Some("Plasencia")), campo("Vendedor", "A", Some("*NA"))];
        let veredicto = nulos(&mal, &dms());
        assert_eq!(veredicto.calificacion, 5.0);
        assert!(veredicto.dms[0].servidores[0].nota.contains("Vendedor"), "{}", veredicto.dms[0].servidores[0].nota);
    }

    #[test]
    fn un_nulo_en_cualquier_dimension_cuenta() {
        let mal = vec![campo("Tipo de vehículo", "A", None)];
        assert_eq!(nulos(&mal, &dms()).calificacion, 5.0);
    }
}
