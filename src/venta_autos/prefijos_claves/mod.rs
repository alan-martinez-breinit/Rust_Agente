//! Criterio de prefijos en las claves de Clientes del cubo «Venta Autos» (6.1 de la rúbrica).
//!
//! Se revisan los clientes **del mes** de cada servidor: los que tienen unidades vendidas
//! distintas de cero entre el día 1 y hoy. La clave de cada uno (la que Artus muestra junto
//! al nombre, por ejemplo `BDI-107273`) debe traer un prefijo alfanumérico junto al guion:
//! - Para la mayoría de clientes, el prefijo va **antes** del primer guion: `S1-`, `123-`,
//!   `BDI-`, `STT-`, `S09-HYP-131910`. Lo que sigue no importa.
//! - SUNROAD escribe el prefijo **después** del guion (`507681-21`, `7156-19`): se lee lo
//!   que va después del último guion.
//!
//! Una clave está mal si no tiene guion (`*NA`, `29319`, `C019322`) o si le falta el prefijo del
//! lado que corresponde (`-123` para el primer caso).
//!
//! Un registro con prefijo cuyo cliente es `NA` (por ejemplo `S15-NA`) no entra en la evaluación:
//! ni sube ni baja la calificación, pero se avisa que se encontró.
//!
//! Calificación por servidor, todo o nada: 10 si todos sus clientes del mes tienen prefijo;
//! 5 si al menos uno no lo tiene, sin importar cuántos fallen. El DMS es el promedio de sus
//! servidores y el cubo el promedio de sus DMS, como en los demás criterios.
//!
//! La regla es pura: recibe las filas ya leídas (ver [`datos`]).

pub mod claves;
pub mod datos;

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

/// Calificación de un servidor con prefijo en todos sus clientes del mes.
pub const CALIFICACION_MAXIMA: f64 = 10.0;
/// Calificación de un servidor con al menos un cliente sin prefijo.
pub const CALIFICACION_CON_FALLA: f64 = 5.0;
/// Cuántas claves sin prefijo se citan en la nota de un servidor.
const EJEMPLOS: usize = 10;
/// Clientes que escriben el prefijo después del guion.
const CLIENTES_PREFIJO_AL_FINAL: [&str; 1] = ["SUNROAD"];

const SIN_SERVIDOR: &str = "(sin servidor)";
const SIN_DMS: &str = "(sin DMS)";
const SIN_CLAVE: &str = "(sin clave)";

/// Lado de la clave donde va el prefijo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Formato {
    /// Prefijo antes del primer guion.
    AlInicio,
    /// Prefijo después del último guion.
    AlFinal,
}

/// Formato de prefijo de un cliente. Por omisión, al inicio.
pub fn formato_de_cliente(identificador: &str) -> Formato {
    if CLIENTES_PREFIJO_AL_FINAL.iter().any(|c| c.eq_ignore_ascii_case(identificador)) {
        Formato::AlFinal
    } else {
        Formato::AlInicio
    }
}

/// Una fila de la matriz: servidor, clave del cliente y sus unidades vendidas. Artus puede
/// repartir un mismo cliente en varias filas (por día): se suman por servidor y clave.
#[derive(Debug, Clone)]
pub struct FilaDeCliente {
    pub servidor: Option<String>,
    pub clave: Option<String>,
    pub unidades: f64,
    /// El nombre del cliente es «NA» (mal homologado) y su clave con prefijo cumple: pasa, pero se avisa.
    pub advertencia: bool,
}

/// Un servidor: sus clientes del mes y los que no tienen prefijo.
#[derive(Debug, Clone, Serialize)]
pub struct ServidorPrefijos {
    pub servidor: String,
    pub calificacion: f64,
    pub clientes_evaluados: usize,
    /// Todas las claves del mes que se evaluaron (con y sin prefijo), ordenadas. Para mostrar cada cliente en la modal.
    pub claves_evaluadas: Vec<String>,
    pub claves_sin_prefijo: Vec<String>,
    /// Claves que cumplen, pero cuyo nombre de cliente es «NA» (mal homologado): se avisan.
    pub claves_con_advertencia: Vec<String>,
    /// Registros con prefijo cuyo cliente es NA (`S15-NA`): no entran en la evaluación, solo se avisan.
    pub registros_na: Vec<String>,
    /// Por qué sacó esa calificación.
    pub nota: String,
}

/// Un DMS: promedio de sus servidores.
#[derive(Debug, Clone, Serialize)]
pub struct DmsPrefijos {
    pub dms: String,
    pub calificacion: f64,
    pub servidores: Vec<ServidorPrefijos>,
}

/// Resultado del criterio para un cliente de Artus: promedio de sus DMS.
#[derive(Debug, Clone)]
pub struct Veredicto {
    pub calificacion: f64,
    pub dms: Vec<DmsPrefijos>,
    pub motivo: String,
}

/// Califica los prefijos de las claves de Clientes por servidor, DMS y cubo.
pub fn prefijos(filas: &[FilaDeCliente], formato: Formato, dms_de: &BTreeMap<String, String>) -> Veredicto {
    // Unidades del mes por (servidor, clave): solo cuentan los clientes con unidades distintas de cero.
    let mut sumas: BTreeMap<(String, String), f64> = BTreeMap::new();
    let mut advertidas: BTreeSet<(String, String)> = BTreeSet::new();
    for fila in filas {
        let servidor = fila.servidor.clone().unwrap_or_else(|| SIN_SERVIDOR.to_string());
        let clave = fila.clave.clone().unwrap_or_else(|| SIN_CLAVE.to_string());
        if fila.advertencia {
            advertidas.insert((servidor.clone(), clave.clone()));
        }
        *sumas.entry((servidor, clave)).or_insert(0.0) += fila.unidades;
    }
    let mut clientes_por_servidor: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for ((servidor, clave), unidades) in sumas {
        if unidades.abs() > 1e-9 {
            clientes_por_servidor.entry(servidor).or_default().push(clave);
        }
    }

    let mut por_dms: BTreeMap<String, Vec<ServidorPrefijos>> = BTreeMap::new();
    for (servidor, claves) in clientes_por_servidor {
        let nombre_servidor = servidor.clone();
        let (registros_na, evaluadas): (Vec<String>, Vec<String>) =
            claves.into_iter().partition(|clave| es_registro_na(clave, formato) && !advertidas.contains(&(nombre_servidor.clone(), clave.clone())));
        let sin_prefijo: Vec<String> = evaluadas.iter().filter(|clave| !clave_valida(clave, formato)).cloned().collect();
        let calificacion = if sin_prefijo.is_empty() { CALIFICACION_MAXIMA } else { CALIFICACION_CON_FALLA };
        let nota = nota_del_servidor(&servidor, calificacion, evaluadas.len(), &sin_prefijo, &registros_na, formato);
        let dms = dms_de.get(&servidor).cloned().unwrap_or_else(|| SIN_DMS.to_string());
        por_dms.entry(dms).or_default().push(ServidorPrefijos {
            servidor,
            calificacion,
            clientes_evaluados: evaluadas.len(),
            claves_con_advertencia: evaluadas
                .iter()
                .filter(|clave| advertidas.contains(&(nombre_servidor.clone(), (*clave).clone())))
                .cloned()
                .collect(),
            claves_evaluadas: evaluadas,
            claves_sin_prefijo: sin_prefijo,
            registros_na,
            nota,
        });
    }

    let dms: Vec<DmsPrefijos> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let calificaciones: Vec<f64> = servidores.iter().map(|s| s.calificacion).collect();
            DmsPrefijos {
                dms: nombre,
                calificacion: promedio(&calificaciones),
                servidores,
            }
        })
        .collect();

    if dms.is_empty() {
        return Veredicto {
            calificacion: 0.0,
            dms,
            motivo: "Sin clientes con unidades vendidas en el mes.".to_string(),
        };
    }

    let calificaciones_de_dms: Vec<f64> = dms.iter().map(|d| d.calificacion).collect();
    let calificacion = promedio(&calificaciones_de_dms);

    // El motivo es un resumen corto: qué clientes fallan en cada servidor va en el detalle del servidor, no aquí.
    let total: usize = dms.iter().map(|d| d.servidores.len()).sum();
    let con_falla = dms.iter().flat_map(|d| d.servidores.iter()).filter(|s| !s.claves_sin_prefijo.is_empty()).count();
    let con_na = dms.iter().flat_map(|d| d.servidores.iter()).filter(|s| !s.registros_na.is_empty()).count();
    let mut motivo = if con_falla == 0 {
        format!("Los {total} servidores tienen prefijo en todos sus clientes del mes.")
    } else {
        format!("{con_falla} de {total} servidores sacaron {CALIFICACION_CON_FALLA:.0} por tener clientes del mes sin prefijo.")
    };
    if con_na > 0 {
        motivo.push_str(&format!(" {con_na} de {total} servidores tienen registros con NA, que no entran en la evaluación."));
    }

    Veredicto {
        calificacion,
        dms,
        motivo,
    }
}

/// «El servidor X sacó 5 porque tiene un prefijo en *NA.»
fn nota_del_servidor(
    servidor: &str,
    calificacion: f64,
    clientes: usize,
    sin_prefijo: &[String],
    registros_na: &[String],
    formato: Formato,
) -> String {
    let mut nota = if sin_prefijo.is_empty() {
        format!("El servidor {servidor} sacó {calificacion:.0}: sus {clientes} clientes del mes tienen prefijo.")
    } else {
        let lado = match formato {
            Formato::AlInicio => "antes del guion",
            Formato::AlFinal => "después del guion",
        };
        let articulo = if sin_prefijo.len() == 1 { "un prefijo" } else { "prefijos" };
        format!(
            "El servidor {servidor} sacó {calificacion:.0} porque tiene {articulo} en {} (le falta el prefijo {lado}; {} de {clientes} clientes del mes).",
            claves_citadas(sin_prefijo),
            sin_prefijo.len()
        )
    };
    if !registros_na.is_empty() {
        nota.push_str(&format!(
            " Se encontró el registro con NA {}, que no entra en la evaluación.",
            claves_citadas(registros_na)
        ));
    }
    nota
}

/// Un registro con prefijo válido cuyo cliente es `NA` (`S15-NA`): no se evalúa, solo se avisa.
/// Una clave sin prefijo, como `*NA`, no es un registro NA: es una clave mal formada y sí se evalúa.
fn es_registro_na(clave: &str, formato: Formato) -> bool {
    match formato {
        Formato::AlInicio => clave
            .split_once('-')
            .is_some_and(|(prefijo, resto)| es_prefijo(prefijo) && resto.eq_ignore_ascii_case("NA")),
        Formato::AlFinal => clave
            .rsplit_once('-')
            .is_some_and(|(base, prefijo)| base.eq_ignore_ascii_case("NA") && es_prefijo(prefijo)),
    }
}

/// Las primeras claves sin prefijo, separadas por coma.
fn claves_citadas(claves: &[String]) -> String {
    let mut citadas: Vec<&str> = claves.iter().take(EJEMPLOS).map(String::as_str).collect();
    if claves.len() > EJEMPLOS {
        citadas.push("…");
    }
    citadas.join(", ")
}

/// Válida según el formato: hay guion y el prefijo del lado correspondiente es
/// alfanumérico, sin espacios ni signos.
pub fn clave_valida(clave: &str, formato: Formato) -> bool {
    match formato {
        Formato::AlInicio => {
            let Some((prefijo, _)) = clave.split_once('-') else {
                return false;
            };
            es_prefijo(prefijo)
        }
        Formato::AlFinal => {
            let Some((base, prefijo)) = clave.rsplit_once('-') else {
                return false;
            };
            !base.is_empty() && es_prefijo(prefijo)
        }
    }
}

fn es_prefijo(texto: &str) -> bool {
    !texto.is_empty() && texto.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// Promedio redondeado a dos decimales. Lista vacía = 0.
fn promedio(valores: &[f64]) -> f64 {
    if valores.is_empty() {
        return 0.0;
    }
    redondear_a_dos(valores.iter().sum::<f64>() / valores.len() as f64)
}

fn redondear_a_dos(valor: f64) -> f64 {
    (valor * 100.0).round() / 100.0
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn fila(servidor: &str, clave: &str, unidades: f64) -> FilaDeCliente {
        FilaDeCliente {
            servidor: Some(servidor.to_string()),
            clave: Some(clave.to_string()),
            unidades,
            advertencia: false,
        }
    }

    fn dms(pares: &[(&str, &str)]) -> BTreeMap<String, String> {
        pares
            .iter()
            .map(|(servidor, dms)| (servidor.to_string(), dms.to_string()))
            .collect()
    }

    fn servidor<'a>(veredicto: &'a Veredicto, nombre: &str) -> &'a ServidorPrefijos {
        veredicto
            .dms
            .iter()
            .flat_map(|d| d.servidores.iter())
            .find(|s| s.servidor == nombre)
            .expect("servidor en el veredicto")
    }

    #[test]
    fn al_inicio_prefijo_numerico_o_de_texto_antes_del_guion_es_valido() {
        for clave in ["S1-", "S23-70891", "123-", "12-", "1-", "S09-HYP-131910", "BDI-106767", "STT-560459", "C015183-CT018739"] {
            assert!(clave_valida(clave, Formato::AlInicio), "debería ser válida: {clave}");
        }
    }

    #[test]
    fn al_inicio_sin_guion_o_sin_prefijo_no_es_valida() {
        for clave in ["*NA", "29319", "00066232", "69397", "-123", "-", ""] {
            assert!(!clave_valida(clave, Formato::AlInicio), "debería no ser válida: {clave}");
        }
    }

    #[test]
    fn al_final_el_prefijo_va_despues_del_guion() {
        for clave in ["507681-21", "7156-19", "3301-23", "12-1"] {
            assert!(clave_valida(clave, Formato::AlFinal), "debería ser válida: {clave}");
        }
    }

    #[test]
    fn al_final_sin_guion_o_sin_prefijo_al_final_no_es_valida() {
        for clave in ["41965", "507681-", "-21", ""] {
            assert!(!clave_valida(clave, Formato::AlFinal), "debería no ser válida: {clave}");
        }
    }

    #[test]
    fn sunroad_usa_el_formato_al_final_y_los_demas_al_inicio() {
        assert_eq!(formato_de_cliente("SUNROAD"), Formato::AlFinal);
        assert_eq!(formato_de_cliente("sunroad"), Formato::AlFinal);
        assert_eq!(formato_de_cliente("CONTINENTAL"), Formato::AlInicio);
    }

    #[test]
    fn un_servidor_con_prefijo_en_todos_sus_clientes_vale_diez() {
        let filas = vec![fila("BYD Interlomas", "BDI-107273", 1.0), fila("BYD Interlomas", "BDI-107426", 1.0)];
        let veredicto = prefijos(&filas, Formato::AlInicio, &dms(&[("BYD Interlomas", "BPRO")]));
        assert_eq!(servidor(&veredicto, "BYD Interlomas").calificacion, 10.0);
        assert_eq!(veredicto.calificacion, 10.0);
    }

    #[test]
    fn un_cliente_sin_prefijo_baja_el_servidor_a_cinco_sin_importar_cuantos_clientes_tenga() {
        // Cinco clientes con prefijo y uno sin prefijo («29319»): el servidor sale 5.
        let filas = vec![
            fila("BYD Interlomas", "29319", 2.0),
            fila("BYD Interlomas", "BDI-107273", 1.0),
            fila("BYD Interlomas", "BDI-107426", 1.0),
            fila("BYD Interlomas", "BDI-107448", 1.0),
            fila("BYD Interlomas", "BDI-107573", 1.0),
            fila("BYD Interlomas", "BDI-48677", 1.0),
        ];
        let veredicto = prefijos(&filas, Formato::AlInicio, &dms(&[("BYD Interlomas", "BPRO")]));
        let byd = servidor(&veredicto, "BYD Interlomas");
        assert_eq!(byd.calificacion, 5.0);
        assert_eq!(byd.clientes_evaluados, 6);
        assert_eq!(byd.claves_sin_prefijo, vec!["29319".to_string()]);
        assert!(byd.nota.contains("BYD Interlomas"), "nota: {}", byd.nota);
        assert!(byd.nota.contains("sacó 5 porque tiene un prefijo en 29319"), "nota: {}", byd.nota);
        assert!(veredicto.motivo.contains("1 de 1 servidores sacaron 5"));
    }

    #[test]
    fn el_cliente_con_clave_star_na_cuenta_como_sin_prefijo() {
        // «*NA» como clave es una clave mal homologada: sin prefijo, así que el servidor sale 5.
        let filas = vec![fila("BYD Interlomas", "*NA", 2.0), fila("BYD Interlomas", "BDI-107273", 1.0)];
        let veredicto = prefijos(&filas, Formato::AlInicio, &dms(&[("BYD Interlomas", "BPRO")]));
        let byd = servidor(&veredicto, "BYD Interlomas");
        assert_eq!(byd.calificacion, 5.0);
        assert_eq!(byd.claves_sin_prefijo, vec!["*NA".to_string()]);
    }

    #[test]
    fn un_nombre_na_con_clave_con_prefijo_pasa_y_se_avisa() {
        // «GWT-NA» con cliente «NA»: cumple por su prefijo, pero el nombre está mal homologado: advertencia.
        let filas = vec![
            FilaDeCliente { servidor: Some("Hyundai Metepec".into()), clave: Some("GWT-NA".into()), unidades: 1.0, advertencia: true },
            fila("Hyundai Metepec", "BDI-1", 1.0),
        ];
        let veredicto = prefijos(&filas, Formato::AlInicio, &dms(&[("Hyundai Metepec", "BPRO")]));
        let hyundai = servidor(&veredicto, "Hyundai Metepec");
        assert_eq!(hyundai.calificacion, 10.0);
        assert_eq!(hyundai.claves_con_advertencia, vec!["GWT-NA".to_string()]);
        assert!(hyundai.claves_sin_prefijo.is_empty());
    }

    #[test]
    fn bmw_interlomas_tres_sin_prefijo_valen_cinco_y_el_registro_na_solo_se_avisa() {
        // Claves de BMW Interlomas: tres sin prefijo, siete con prefijo (una con -1 neto) y S15-NA.
        let filas = vec![
            fila("BMW Interlomas", "C019322", 1.0),
            fila("BMW Interlomas", "C019365", 1.0),
            fila("BMW Interlomas", "C019366", 1.0),
            fila("BMW Interlomas", "S15-C013295", -1.0),
            fila("BMW Interlomas", "S15-C013747", 1.0),
            fila("BMW Interlomas", "S15-C015817", 1.0),
            fila("BMW Interlomas", "S15-C017864", 1.0),
            fila("BMW Interlomas", "S15-C019328", 1.0),
            fila("BMW Interlomas", "S15-C019363", 1.0),
            fila("BMW Interlomas", "S15-C019389", 1.0),
            fila("BMW Interlomas", "S15-NA", 1.0),
        ];
        let veredicto = prefijos(&filas, Formato::AlInicio, &dms(&[("BMW Interlomas", "BPRO")]));
        let bmw = servidor(&veredicto, "BMW Interlomas");
        assert_eq!(bmw.calificacion, 5.0);
        assert_eq!(bmw.clientes_evaluados, 10);
        assert_eq!(bmw.claves_evaluadas.len(), 10);
        assert!(bmw.claves_evaluadas.contains(&"S15-C013747".to_string()));
        assert_eq!(bmw.claves_sin_prefijo, vec!["C019322".to_string(), "C019365".to_string(), "C019366".to_string()]);
        assert_eq!(bmw.registros_na, vec!["S15-NA".to_string()]);
        assert!(bmw.nota.contains("sacó 5 porque tiene prefijos en C019322, C019365, C019366"), "nota: {}", bmw.nota);
        assert!(bmw.nota.contains("registro con NA S15-NA, que no entra en la evaluación"), "nota: {}", bmw.nota);
        assert_eq!(
            veredicto.motivo,
            "1 de 1 servidores sacaron 5 por tener clientes del mes sin prefijo. 1 de 1 servidores tienen registros con NA, que no entran en la evaluación."
        );
        assert!(!veredicto.motivo.contains("C019322"), "el motivo no lista clientes");
    }

    #[test]
    fn un_registro_na_con_prefijo_no_baja_la_calificacion_pero_se_avisa() {
        let filas = vec![fila("A", "S15-C1", 1.0), fila("A", "S15-NA", 1.0)];
        let veredicto = prefijos(&filas, Formato::AlInicio, &dms(&[("A", "X")]));
        let a = servidor(&veredicto, "A");
        assert_eq!(a.calificacion, 10.0);
        assert_eq!(a.clientes_evaluados, 1);
        assert_eq!(a.registros_na, vec!["S15-NA".to_string()]);
        assert!(a.nota.contains("S15-NA"));
    }

    #[test]
    fn la_clave_na_sin_prefijo_si_se_evalua_y_falla() {
        // *NA no es un registro NA con prefijo: es una clave mal formada.
        assert!(!es_registro_na("*NA", Formato::AlInicio));
        assert!(!es_registro_na("NA", Formato::AlInicio));
        assert!(es_registro_na("S15-NA", Formato::AlInicio));
        assert!(es_registro_na("s15-na", Formato::AlInicio));
        assert!(!es_registro_na("S15-NA1", Formato::AlInicio));
    }

    #[test]
    fn varios_clientes_sin_prefijo_siguen_valiendo_cinco() {
        let filas = vec![fila("A", "C019322", 1.0), fila("A", "29319", 3.0), fila("A", "S1-10", 1.0)];
        let veredicto = prefijos(&filas, Formato::AlInicio, &dms(&[("A", "X")]));
        let a = servidor(&veredicto, "A");
        assert_eq!(a.calificacion, 5.0);
        assert_eq!(a.claves_sin_prefijo.len(), 2);
        assert!(a.nota.contains("prefijos en 29319, C019322"), "nota: {}", a.nota);
    }

    #[test]
    fn un_cliente_sin_unidades_en_el_mes_no_cuenta() {
        // *NA con 0 unidades (o que se compensa a 0) no es cliente del mes.
        let filas = vec![fila("A", "*NA", 0.0), fila("A", "S1-10", 1.0), fila("A", "29319", 1.0), fila("A", "29319", -1.0)];
        let veredicto = prefijos(&filas, Formato::AlInicio, &dms(&[("A", "X")]));
        let a = servidor(&veredicto, "A");
        assert_eq!(a.calificacion, 10.0);
        assert_eq!(a.clientes_evaluados, 1);
    }

    #[test]
    fn las_filas_de_un_mismo_cliente_se_suman_por_servidor() {
        // Dos filas del mismo cliente en el mismo servidor (por día): es un solo cliente.
        let filas = vec![fila("A", "BDI-1", 1.0), fila("A", "BDI-1", 2.0)];
        let veredicto = prefijos(&filas, Formato::AlInicio, &dms(&[("A", "X")]));
        assert_eq!(servidor(&veredicto, "A").clientes_evaluados, 1);
    }

    #[test]
    fn el_mismo_cliente_en_otro_servidor_se_evalua_aparte() {
        let filas = vec![fila("A", "29319", 1.0), fila("B", "*NA", 0.0), fila("B", "BDI-1", 1.0)];
        let veredicto = prefijos(&filas, Formato::AlInicio, &dms(&[("A", "X"), ("B", "X")]));
        assert_eq!(servidor(&veredicto, "A").calificacion, 5.0);
        assert_eq!(servidor(&veredicto, "B").calificacion, 10.0);
    }

    #[test]
    fn el_dms_y_el_cubo_promedian() {
        // DMS X: servidor A con 10. DMS Y: servidor B con 5. Cubo = 7.5.
        let filas = vec![fila("A", "S1-1", 1.0), fila("B", "29319", 1.0)];
        let veredicto = prefijos(&filas, Formato::AlInicio, &dms(&[("A", "X"), ("B", "Y")]));
        assert_eq!(veredicto.dms.len(), 2);
        assert_eq!(veredicto.calificacion, 7.5);
    }

    #[test]
    fn un_servidor_sin_dms_queda_marcado() {
        let filas = vec![fila("A", "S1-1", 1.0)];
        let veredicto = prefijos(&filas, Formato::AlInicio, &BTreeMap::new());
        assert_eq!(veredicto.dms[0].dms, SIN_DMS);
    }

    #[test]
    fn sunroad_revisa_el_prefijo_despues_del_guion() {
        let filas = vec![fila("A", "507681-21", 1.0), fila("A", "7156-19", 1.0)];
        let veredicto = prefijos(&filas, Formato::AlFinal, &dms(&[("A", "X")]));
        assert_eq!(servidor(&veredicto, "A").calificacion, 10.0);
    }

    #[test]
    fn sin_clientes_del_mes_vale_cero() {
        let veredicto = prefijos(&[], Formato::AlInicio, &BTreeMap::new());
        assert_eq!(veredicto.calificacion, 0.0);
        assert!(veredicto.dms.is_empty());
    }
}
