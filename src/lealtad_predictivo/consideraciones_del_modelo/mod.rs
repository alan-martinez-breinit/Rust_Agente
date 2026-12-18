//! Criterio «Consideraciones del modelo» del cubo «Lealtad Predictivo» (skill `Lealtad_Predictivo/5-consideraciones-del-modelo`):
//! deben aparecer los 4 tipos de razón de próximo servicio: **KMS, Tiempo, MTTO y Primer Servicio**. En el frontend es
//! «Lealtad predictivo de todos los tipos»; en el JSON se llama «Lealtad predictivo» (el nombre que reconoce el backend).
//!
//! Procedimiento: se listan los valores distintos de Razón Próximo Servicio del DMS (todas las filas de sus servidores, con
//! `cantidad-de-vins` distinto de 0, en el mes en curso) y se comparan, sin distinguir mayúsculas, acentos ni espacios de
//! más, con los 4 tipos. La coincidencia es literal: un valor distinto («Mtto 6 meses», «Por Kilometraje Anticipado») no
//! suma ni resta y se anota. «*NA» y vacío tampoco suman.
//!
//! Calificación: 10 × (tipos que aparecen / 4), redondeada al entero más cercano (la mitad sube): 4 → 10, 3 → 8, 2 → 5,
//! 1 → 3, 0 → 0. El DMS usa todas las filas de sus servidores; el examen de cada servidor usa sus propias filas y es solo
//! informativo. El cubo promedia sus DMS con nota. Sin filas: sin nota.
//!
//! Esta parte es pura: recibe el campo ya leído (el mismo que lee el criterio de Nulls).

use std::collections::{BTreeMap, BTreeSet};

use crate::backend::normalizar;
use crate::inventario_autos::nulos::{CampoAdicional, FilaDeCampo};
use crate::objetivo_autos::homologacion::{dms_de_servidor, promedio};

/// Los 4 tipos de razón de próximo servicio.
pub const TIPOS: [&str; 4] = ["KMS", "Tiempo", "MTTO", "Primer Servicio"];

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Deben aparecer los 4 tipos de razón de próximo servicio: KMS, Tiempo, MTTO y Primer Servicio (coincidencia literal, sin distinguir mayúsculas ni acentos). Califica 10 × (tipos que aparecen / 4), redondeada al entero más cercano.";

const SIN_SERVIDOR: &str = "(sin servidor)";
const VACIO: &str = "(vacío)";

/// El examen de un DMS o de un servidor.
#[derive(Debug, Clone)]
pub struct Examen {
    pub calificacion: f64,
    /// Los tipos que aparecen, en el orden de `TIPOS`.
    pub aparecen: Vec<&'static str>,
    pub nota: String,
}

/// Un servidor con su examen sobre sus propias filas (solo informativo).
#[derive(Debug, Clone)]
pub struct ServidorRazones {
    pub servidor: String,
    pub examen: Option<Examen>,
}

/// Un DMS con su examen sobre todas sus filas y el detalle por servidor.
#[derive(Debug, Clone)]
pub struct DmsRazones {
    pub dms: String,
    pub examen: Option<Examen>,
    pub servidores: Vec<ServidorRazones>,
}

/// Resultado del criterio: el promedio de los DMS con nota (`None` si ninguno tiene nota).
#[derive(Debug, Clone)]
pub struct Veredicto {
    pub calificacion: Option<f64>,
    pub dms: Vec<DmsRazones>,
    pub motivo: String,
}

/// Clave de comparación: sin mayúsculas, acentos, signos ni espacios.
fn clave(texto: &str) -> String {
    normalizar(texto)
}

/// Califica el examen sobre estos valores de Razón Próximo Servicio. `None` si no hay filas.
pub fn examen(filas: &[&FilaDeCampo]) -> Option<Examen> {
    if filas.is_empty() {
        return None;
    }
    let valores: BTreeSet<String> = filas
        .iter()
        .map(|fila| match fila.valor.as_deref().map(str::trim) {
            None | Some("") => VACIO.to_string(),
            Some(texto) => texto.to_string(),
        })
        .collect();
    let claves_de_los_valores: BTreeSet<String> = valores.iter().map(|valor| clave(valor)).collect();

    let aparecen: Vec<&'static str> =
        TIPOS.iter().copied().filter(|tipo| claves_de_los_valores.contains(&clave(tipo))).collect();
    let faltan: Vec<&str> = TIPOS.iter().copied().filter(|tipo| !aparecen.contains(tipo)).collect();
    let ajenos: Vec<&str> = valores
        .iter()
        .map(String::as_str)
        .filter(|valor| !TIPOS.iter().any(|tipo| clave(tipo) == clave(valor)))
        .collect();

    let ganado = 10.0 * aparecen.len() as f64 / TIPOS.len() as f64;
    let calificacion = ((ganado + 0.5).floor()).clamp(0.0, 10.0);

    let mut partes = vec![format!("Aparece {} de {} tipos", aparecen.len(), TIPOS.len())];
    if !aparecen.is_empty() {
        partes[0].push_str(&format!(" ({})", aparecen.join(", ")));
    }
    if !faltan.is_empty() {
        partes.push(format!("faltan {}", faltan.join(", ")));
    }
    if !ajenos.is_empty() {
        partes.push(format!("el cubo también trae {}, que no son de los 4 tipos", ajenos.join(", ")));
    }
    let nota = format!(
        "{} → 10 × {}/{} = {ganado:.1}, calificación {calificacion:.0}",
        partes.join("; "),
        aparecen.len(),
        TIPOS.len()
    );
    Some(Examen { calificacion, aparecen, nota })
}

/// Califica Razón Próximo Servicio por DMS y cubo. `campo` es la dimensión leída (servidor + razón); `dms_de` lleva
/// servidor → DMS.
pub fn razones(campo: &CampoAdicional, dms_de: &BTreeMap<String, String>) -> Veredicto {
    let mut por_dms: BTreeMap<String, Vec<&FilaDeCampo>> = BTreeMap::new();
    for fila in &campo.filas {
        let servidor = fila.servidor.as_deref().unwrap_or(SIN_SERVIDOR);
        por_dms.entry(dms_de_servidor(dms_de, servidor)).or_default().push(fila);
    }

    let dms: Vec<DmsRazones> = por_dms
        .into_iter()
        .map(|(nombre, del_dms)| {
            let mut por_servidor: BTreeMap<&str, Vec<&FilaDeCampo>> = BTreeMap::new();
            for fila in &del_dms {
                por_servidor.entry(fila.servidor.as_deref().unwrap_or(SIN_SERVIDOR)).or_default().push(fila);
            }
            let servidores = por_servidor
                .into_iter()
                .map(|(servidor, del_servidor)| ServidorRazones { servidor: servidor.to_string(), examen: examen(&del_servidor) })
                .collect();
            DmsRazones { dms: nombre, examen: examen(&del_dms), servidores }
        })
        .collect();

    let calificaciones: Vec<f64> = dms.iter().filter_map(|d| d.examen.as_ref().map(|e| e.calificacion)).collect();
    if calificaciones.is_empty() {
        return Veredicto {
            calificacion: None,
            dms,
            motivo: "Sin filas de Lealtad Predictivo con Razón Próximo Servicio en el periodo.".to_string(),
        };
    }
    let motivo = format!(
        "Promedio de {} DMS con nota; cada DMS se califica con los tipos de razón que traen todas sus filas.",
        calificaciones.len()
    );
    Veredicto { calificacion: Some(promedio(&calificaciones)), dms, motivo }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn fila(servidor: &str, valor: Option<&str>) -> FilaDeCampo {
        FilaDeCampo { servidor: Some(servidor.to_string()), valor: valor.map(str::to_string), unidades: 1.0 }
    }

    fn campo(filas: Vec<FilaDeCampo>) -> CampoAdicional {
        CampoAdicional { nombre: "Razón Próximo Servicio".to_string(), filas }
    }

    fn dms() -> BTreeMap<String, String> {
        BTreeMap::from([("A".to_string(), "BPRO".to_string()), ("B".to_string(), "BPRO".to_string())])
    }

    #[test]
    fn los_cuatro_tipos_valen_diez_sin_importar_mayusculas() {
        let filas = vec![fila("A", Some("kms")), fila("A", Some("TIEMPO")), fila("A", Some("Mtto")), fila("A", Some("Primer Servicio"))];
        let veredicto = razones(&campo(filas), &dms());
        assert_eq!(veredicto.calificacion, Some(10.0));
    }

    #[test]
    fn tres_de_cuatro_valen_ocho_y_dice_cual_falta() {
        let filas = vec![fila("A", Some("Tiempo")), fila("A", Some("Mtto")), fila("A", Some("Primer Servicio")), fila("A", Some("*NA"))];
        let examen = razones(&campo(filas), &dms()).dms[0].examen.clone().expect("examen");
        assert_eq!(examen.calificacion, 8.0);
        assert!(examen.nota.contains("faltan KMS"), "{}", examen.nota);
        assert!(examen.nota.contains("*NA"), "{}", examen.nota);
    }

    #[test]
    fn un_solo_tipo_vale_tres_y_ninguno_vale_cero() {
        let uno = razones(&campo(vec![fila("A", Some("Tiempo"))]), &dms());
        assert_eq!(uno.calificacion, Some(3.0));
        let ninguno = razones(&campo(vec![fila("A", Some("Mtto 6 meses")), fila("A", None)]), &dms());
        assert_eq!(ninguno.calificacion, Some(0.0));
    }

    #[test]
    fn la_coincidencia_es_literal() {
        let filas = vec![fila("A", Some("Mtto 6 meses")), fila("A", Some("Por Kilometraje Anticipado"))];
        let examen = razones(&campo(filas), &dms()).dms[0].examen.clone().expect("examen");
        assert!(examen.aparecen.is_empty());
        assert!(examen.nota.contains("Mtto 6 meses"), "{}", examen.nota);
    }

    #[test]
    fn el_dms_junta_a_sus_servidores_y_el_servidor_es_informativo() {
        // A trae Tiempo y B trae Mtto: el DMS tiene 2 tipos (5); cada servidor tiene 1 (3).
        let filas = vec![fila("A", Some("Tiempo")), fila("B", Some("Mtto"))];
        let veredicto = razones(&campo(filas), &dms());
        assert_eq!(veredicto.dms.len(), 1);
        assert_eq!(veredicto.dms[0].examen.as_ref().map(|e| e.calificacion), Some(5.0));
        let por_servidor: Vec<Option<f64>> = veredicto.dms[0].servidores.iter().map(|s| s.examen.as_ref().map(|e| e.calificacion)).collect();
        assert_eq!(por_servidor, vec![Some(3.0), Some(3.0)]);
    }

    #[test]
    fn el_cubo_promedia_sus_dms_y_sin_filas_no_hay_nota() {
        let dms = BTreeMap::from([("A".to_string(), "BPRO".to_string()), ("B".to_string(), "TXT".to_string())]);
        let filas = vec![
            fila("A", Some("KMS")), fila("A", Some("Tiempo")), fila("A", Some("MTTO")), fila("A", Some("Primer Servicio")),
            fila("B", Some("Tiempo")), fila("B", Some("Mtto")),
        ];
        // BPRO: 10. TXT: 5. Cubo: 7.5.
        assert_eq!(razones(&campo(filas), &dms).calificacion, Some(7.5));
        assert_eq!(razones(&campo(Vec::new()), &dms).calificacion, None);
    }
}
