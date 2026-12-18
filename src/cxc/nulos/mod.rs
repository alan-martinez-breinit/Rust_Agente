//! Criterio «Nulls o *NA» del cubo «CxC» (skill `CxC/3-nulls-o-na`).
//!
//! La skill pide 6 dimensiones sin NULL ni *NA: Compañía, Sucursal, Área de Negocio, Cliente, **Rango Antigüedad** (la que
//! este cubo agrega a la regla de siempre) y Marca Sucursal. Además se revisan las dimensiones que usan los demás criterios
//! del cubo: Folio, Fecha (Información actualizada y obligatorios del Formateo de datos) y Fecha Venc (Formateo de datos).
//! Una dimensión que el cubo del cliente no trae (Plasencia II no trae Área de Negocio) no se revisa.
//!
//! Se leen una sola vez, junto con las del Formateo de datos (`formateo_default`), y aquí solo se eligen las que toca
//! revisar. Cada una cuenta como una dimensión más del servidor y no debe traer nulo, vacío, «NULL» ni `*NA`; el «NA» sin
//! asterisco no es de este criterio. Todo o nada por servidor: 10 si todas cumplen y 5 si alguna falla; el DMS promedia a
//! sus servidores y el cubo a sus DMS. Reutiliza la calificación de Inventario Autos (`inventario_autos::nulos`).

use std::collections::{BTreeMap, BTreeSet};

use crate::backend::normalizar;
use crate::inventario_autos::nulos::{CampoAdicional, nulos_de};
use crate::venta_autos::nulls_na_vacios::Veredicto;

/// Nombres (normalizados) de las dimensiones que se revisan.
const REVISADAS: [&str; 13] = [
    "COMPANIA",
    "COMPANIAS",
    "RAZONSOCIAL",
    "SUCURSAL",
    "AREADENEGOCIO",
    "CLIENTE",
    "CLIENTES",
    "RANGOANTIGUEDAD",
    "MARCASUCURSAL",
    "FOLIO",
    "FECHA",
    "FECHAVENC",
    "FECHAVENCIMIENTO",
];

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Compañía, Sucursal, Área de Negocio, Cliente, Rango Antigüedad y Marca Sucursal, y además Folio, Fecha y Fecha Venc (las que usan los demás criterios), no deben tener NULL, *NA ni vacíos (la dimensión que el cubo no trae no se revisa). El servidor vale 10 si todo cumple y 5 si algo falla.";

/// `true` si la dimensión se revisa en este criterio, por su slug o su nombre en el cubo.
pub fn es_revisada(slug: &str, nombre: &str) -> bool {
    [normalizar(slug), normalizar(nombre)].iter().any(|clave| REVISADAS.contains(&clave.as_str()))
}

/// Los nombres de las dimensiones leídas (`por_leer`: slug y nombre) que se revisan aquí.
pub fn nombres_revisados(por_leer: &[(String, String)]) -> BTreeSet<String> {
    por_leer.iter().filter(|(slug, nombre)| es_revisada(slug, nombre)).map(|(_, nombre)| nombre.clone()).collect()
}

/// Califica nulos, *NA o vacíos de CxC por servidor, DMS y cubo. `campos` son las dimensiones leídas; solo cuentan las
/// que están en `revisados` (por nombre).
pub fn nulos(campos: &[CampoAdicional], revisados: &BTreeSet<String>, dms_de: &BTreeMap<String, String>) -> Veredicto {
    let elegidos: Vec<CampoAdicional> = campos.iter().filter(|campo| revisados.contains(&campo.nombre)).cloned().collect();
    nulos_de(&[], &[], &elegidos, "CxC", dms_de)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::inventario_autos::nulos::FilaDeCampo;

    fn par(slug: &str, nombre: &str) -> (String, String) {
        (slug.to_string(), nombre.to_string())
    }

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
    fn se_revisan_las_de_la_skill_y_las_de_los_otros_criterios() {
        let por_leer = vec![
            par("compania", "Compania"),
            par("sucursal", "Sucursal"),
            par("area-de-negocio", "Area de Negocio"),
            par("clientes", "Clientes"),
            par("rango-antiguedad", "Rango Antiguedad"),
            par("marca-sucursal", "Marca Sucursal"),
            par("folio", "Folio"),
            par("fecha", "Fecha"),
            par("fecha-venc", "Fecha Venc"),
            par("telefono", "Telefono"),
            par("fecha-venc-2", "Fecha Venc 2"),
            par("fec-finop", "Fec_finOP"),
            par("vencido-por-vencer", "Vencido/Por Vencer"),
        ];
        let revisados = nombres_revisados(&por_leer);
        assert_eq!(revisados.len(), 9);
        assert!(revisados.contains("Rango Antiguedad"));
        assert!(!revisados.contains("Telefono"));
        assert!(!revisados.contains("Fecha Venc 2"));
    }

    #[test]
    fn un_nulo_en_rango_antiguedad_baja_el_servidor_a_cinco() {
        let revisados: BTreeSet<String> = ["Compañía", "Rango Antiguedad"].iter().map(|n| n.to_string()).collect();
        let bien = vec![campo("Compañía", Some("Plasencia")), campo("Rango Antiguedad", Some("00-30 Dias"))];
        assert_eq!(nulos(&bien, &revisados, &dms()).calificacion, 10.0);

        let mal = vec![campo("Compañía", Some("Plasencia")), campo("Rango Antiguedad", None)];
        let veredicto = nulos(&mal, &revisados, &dms());
        assert_eq!(veredicto.calificacion, 5.0);
        assert!(veredicto.dms[0].servidores[0].nota.contains("Rango Antiguedad"), "{}", veredicto.dms[0].servidores[0].nota);
    }

    #[test]
    fn lo_que_no_se_revisa_no_baja_la_nota() {
        let revisados: BTreeSet<String> = ["Compañía"].iter().map(|n| n.to_string()).collect();
        let campos = vec![campo("Compañía", Some("Plasencia")), campo("Telefono", None)];
        assert_eq!(nulos(&campos, &revisados, &dms()).calificacion, 10.0);
    }
}
