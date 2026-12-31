//! Criterio «Nulls o *NA» del cubo «Lealtad Predictivo» (skill `Lealtad_Predictivo/3-nulls-o-na`).
//!
//! La skill pide 4 dimensiones sin NULL ni *NA: Compañía, Sucursal, Marca Sucursal y **Razón Próximo Servicio** (la que
//! este cubo agrega a la regla de siempre). Son las dimensiones que usan los criterios del cubo (Homologación y Lealtad
//! predictivo de todos los tipos). El cubo de Plasencia II no trae «Marca Sucursal» (solo «Marca», la del vehículo, que es
//! otra cosa): una dimensión que el cubo no trae no se revisa.
//!
//! Cada dimensión se lee de una en una (servidor + dimensión, indicador `cantidad-de-vins`, mes en curso) y cuenta como una
//! dimensión más del servidor. Ninguna debe traer nulo, vacío, «NULL» ni `*NA`; el «NA» sin asterisco no es de este
//! criterio. Todo o nada por servidor: 10 si todas cumplen y 5 si alguna falla; el DMS promedia a sus servidores y el cubo a
//! sus DMS. Reutiliza la calificación de Inventario Autos (`inventario_autos::nulos`).

use std::collections::BTreeMap;

use crate::backend::normalizar;
use crate::inventario_autos::nulos::{CampoAdicional, nulos_de};
use crate::venta_autos::nulls_na_vacios::Veredicto;

/// Slug de la dimensión Razón Próximo Servicio.
pub const DIMENSION_DE_RAZON: &str = "razon-prox-servicio";

/// Nombres (normalizados) de las dimensiones que se revisan: Compañía (o Razón social), Sucursal, Marca Sucursal, Razón
/// Próximo Servicio y la FechaFinOP que usa Información actualizada.
const REVISADAS: [&str; 8] = [
    "COMPANIA",
    "COMPANIAS",
    "RAZONSOCIAL",
    "SUCURSAL",
    "MARCASUCURSAL",
    "RAZONPROXSERVICIO",
    "FECFINOP",
    "FECHAFINOP",
];

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Todo lo que usa la evaluación no debe tener NULL, *NA ni vacíos: Compañía, Sucursal, Marca Sucursal, Razón Próximo Servicio y FechaFinOP (la dimensión que el cubo no trae no se revisa). El servidor vale 10 si todo cumple y 5 si algo falla.";

/// Las dimensiones que se revisan, en el orden del esquema. Cada una es (slug, nombre).
pub fn dimensiones_a_revisar(nombres: &[(String, String)], dimension_de_servidor: &str) -> Vec<(String, String)> {
    nombres
        .iter()
        .filter(|(slug, nombre)| {
            slug != dimension_de_servidor
                && [normalizar(slug), normalizar(nombre)].iter().any(|clave| REVISADAS.contains(&clave.as_str()))
        })
        .cloned()
        .collect()
}

/// Califica nulos, *NA o vacíos de Lealtad Predictivo por servidor, DMS y cubo. `campos` son las dimensiones leídas.
pub fn nulos(campos: &[CampoAdicional], dms_de: &BTreeMap<String, String>) -> Veredicto {
    nulos_de(&[], &[], campos, "Lealtad Predictivo", dms_de)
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
    fn se_revisan_las_cuatro_de_la_skill_y_las_que_el_cubo_no_trae_se_omiten() {
        let nombres = vec![
            par("dia", "Día"),
            par("servidor", "Servidor"),
            par("compania", "Compania"),
            par("sucursal", "Sucursal"),
            par("marca", "Marca"),
            par("vin", "VIN"),
            par("razon-prox-servicio", "Razon Prox Servicio"),
            par("clientes", "Clientes"),
        ];
        let slugs: Vec<String> = dimensiones_a_revisar(&nombres, "servidor").into_iter().map(|(slug, _)| slug).collect();
        assert_eq!(slugs, vec!["compania", "sucursal", "razon-prox-servicio"]);

        let con_marca_sucursal = vec![par("marca-sucursal", "Marca Sucursal"), par("razon-social", "Razón Social")];
        assert_eq!(dimensiones_a_revisar(&con_marca_sucursal, "servidor").len(), 2);
    }

    #[test]
    fn un_star_na_en_la_razon_baja_el_servidor_a_cinco() {
        let bien = vec![campo("Compañía", Some("Plasencia")), campo("Razon Prox Servicio", Some("Tiempo"))];
        assert_eq!(nulos(&bien, &dms()).calificacion, 10.0);

        let mal = vec![campo("Compañía", Some("Plasencia")), campo("Razon Prox Servicio", Some("*NA"))];
        let veredicto = nulos(&mal, &dms());
        assert_eq!(veredicto.calificacion, 5.0);
        assert!(veredicto.dms[0].servidores[0].nota.contains("Razon Prox Servicio"), "{}", veredicto.dms[0].servidores[0].nota);
    }
}
