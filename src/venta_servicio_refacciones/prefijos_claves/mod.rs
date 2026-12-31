//! Criterio de prefijos en las claves del cubo «Venta Servicio y Refacciones».
//!
//! Se revisan tres vistas del mes (con Venta ($) distinta de 0); en todas, la clave debe traer un prefijo antes del
//! primer guion, igual que en Venta Autos (`406571` o `5/68565698AA`, sin guion, están mal):
//! 1. **Clientes**: Sub tipo venta MANO OBRA, REFACCION o TOT y Tipo venta Serv/Most SERVICIO.
//! 2. **Refacción (servicio)**: Sub tipo venta REFACCION y Tipo venta Serv/Most SERVICIO.
//! 3. **Refacción (todas)**: solo Sub tipo venta REFACCION, sin filtrar el tipo de venta.
//!
//! Calificación por servidor, todo o nada: 10 si todas las vistas cumplen, 5 si alguna falla. Aunque una vista esté bien y
//! otra mal, el servidor saca 5, pero el detalle (`nota` y `claves_sin_prefijo`) dice en cuál vista falló y qué claves.
//! Un servidor sin clientes ni refacciones en ninguna vista queda sin nota. DMS y cubo promedian los que tienen nota.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use chrono::NaiveDate;
use reqwest::Client;
use serde_json::{Value, json};

use crate::artus::SLUG_DEL_CUBO_DE_SERVICIO;
use crate::venta_autos::prefijos_claves::datos::{
    ClientesConClave, Vista, clientes_con_clave_de_vista, clientes_con_clave_de_vistas_con_tipo, miembros_del_cubo,
    recargar_el_catalogo,
};
use crate::venta_autos::prefijos_claves::claves::normalizar;
use crate::venta_autos::prefijos_claves::{
    CALIFICACION_CON_FALLA, CALIFICACION_MAXIMA, DmsPrefijos, Formato, ServidorPrefijos, Veredicto, prefijos,
};
use crate::artus::INDICADOR_DE_VENTA;

const SIN_DMS: &str = "(sin DMS)";
/// Las dimensiones cuyos valores se filtran en las vistas y cuánto vale la lista de miembros guardada.
const DIMENSIONES_DE_FILTRO: [&str; 2] = ["sub-tipo-venta", "tipo-venta-serv-most"];
const VIGENCIA_DE_FILTROS: Duration = Duration::from_secs(180 * 24 * 3600);

type Miembros = BTreeMap<String, Vec<(String, String)>>;

/// Una de las tres vistas: cómo se llama en el detalle y qué se lee.
pub struct DefinicionDeVista {
    pub nombre: &'static str,
    dimension: &'static str,
    sub_tipos: &'static [&'static str],
    tipos_de_venta: &'static [&'static str],
}

pub const VISTAS: [DefinicionDeVista; 3] = [
    DefinicionDeVista {
        nombre: "Clientes (Sub tipo MANO OBRA/REFACCION/TOT, SERVICIO)",
        dimension: "clientes",
        sub_tipos: &["MANO OBRA", "REFACCION", "TOT"],
        tipos_de_venta: &["SERVICIO"],
    },
    DefinicionDeVista {
        nombre: "Refacción (Sub tipo REFACCION, SERVICIO)",
        dimension: "refaccion",
        sub_tipos: &["REFACCION"],
        tipos_de_venta: &["SERVICIO"],
    },
    DefinicionDeVista {
        nombre: "Refacción (Sub tipo REFACCION)",
        dimension: "refaccion",
        sub_tipos: &["REFACCION"],
        tipos_de_venta: &[],
    },
];

impl DefinicionDeVista {
    /// La vista con los filtros ya resueltos a las claves reales del catálogo del cliente. Artus rechaza con
    /// `UNKNOWN_MEMBER` los valores que no son la clave o la descripción exacta de un miembro del cubo.
    fn vista(&self, miembros: &Miembros) -> Result<Vista, String> {
        let mut filtros: Vec<Value> = Vec::new();
        if !self.sub_tipos.is_empty() {
            let claves = claves_de_miembros(miembros, "sub-tipo-venta", self.sub_tipos)?;
            filtros.push(json!({ "dimension": "sub-tipo-venta", "values": claves, "by": "key" }));
        }
        if !self.tipos_de_venta.is_empty() {
            let claves = claves_de_miembros(miembros, "tipo-venta-serv-most", self.tipos_de_venta)?;
            filtros.push(json!({ "dimension": "tipo-venta-serv-most", "values": claves, "by": "key" }));
        }
        Ok(Vista {
            slug_del_cubo: SLUG_DEL_CUBO_DE_SERVICIO.to_string(),
            dimension: self.dimension.to_string(),
            indicador: INDICADOR_DE_VENTA.to_string(),
            filtros,
            cache: format!("servicio_{}_claves", self.dimension),
            es_autos: false,
        })
    }
}

/// Mayúsculas, sin acentos y con espacios colapsados: así «Refacción» y «REFACCION» son el mismo miembro.
fn normalizar_valor(texto: &str) -> String {
    texto
        .trim()
        .to_uppercase()
        .chars()
        .map(|c| match c {
            'Á' | 'À' | 'Ä' => 'A',
            'É' | 'È' | 'Ë' => 'E',
            'Í' | 'Ì' | 'Ï' => 'I',
            'Ó' | 'Ò' | 'Ö' => 'O',
            'Ú' | 'Ù' | 'Ü' => 'U',
            otro => otro,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Las claves reales de los miembros que corresponden a los valores buscados (por descripción o, si no hay
/// descripción que coincida, por clave). Error claro si la dimensión no tiene alguno de los miembros.
fn claves_de_miembros(miembros: &Miembros, dimension: &str, buscados: &[&str]) -> Result<Vec<String>, String> {
    let lista = miembros
        .get(dimension)
        .ok_or_else(|| format!("no hay miembros leídos de la dimensión {dimension}"))?;
    let mut claves: Vec<String> = Vec::new();
    for buscado in buscados {
        let objetivo = normalizar_valor(buscado);
        let de_descripcion: Vec<&str> = lista
            .iter()
            .filter(|(_, descripcion)| normalizar_valor(descripcion) == objetivo)
            .map(|(clave, _)| clave.as_str())
            .collect();
        let encontradas: Vec<&str> = if !de_descripcion.is_empty() {
            de_descripcion
        } else {
            lista
                .iter()
                .filter(|(clave, _)| normalizar_valor(clave) == objetivo)
                .map(|(clave, _)| clave.as_str())
                .collect()
        };
        if encontradas.is_empty() {
            let disponibles: Vec<String> = lista
                .iter()
                .map(|(clave, descripcion)| {
                    if clave == descripcion { clave.clone() } else { format!("{clave} ({descripcion})") }
                })
                .collect();
            return Err(format!(
                "la dimensión {dimension} no tiene el miembro «{buscado}»; miembros disponibles: {}",
                disponibles.join(", ")
            ));
        }
        for clave in encontradas {
            if !claves.iter().any(|c| c == clave) {
                claves.push(clave.to_string());
            }
        }
    }
    Ok(claves)
}

/// Los miembros de las dimensiones filtradas, del caché de medio año o de `members.php` si faltan (o si
/// `RECARGAR_CATALOGO=si`).
async fn miembros_de_filtros(
    http: &Client,
    direccion_api: &str,
    token: &str,
    identificador: &str,
) -> Result<Miembros, String> {
    let nombre = format!("servicio_filtros_{identificador}");
    let recargar = recargar_el_catalogo();
    let mut guardados: Miembros = if recargar {
        BTreeMap::new()
    } else {
        crate::cache::leer(&nombre, VIGENCIA_DE_FILTROS)
            .and_then(|texto| serde_json::from_str(&texto).ok())
            .unwrap_or_default()
    };
    let mut cambiaron = false;
    for dimension in DIMENSIONES_DE_FILTRO {
        if !recargar && guardados.contains_key(dimension) {
            continue;
        }
        let miembros = miembros_del_cubo(http, direccion_api, token, SLUG_DEL_CUBO_DE_SERVICIO, dimension)
            .await
            .map_err(|error| format!("no se pudieron leer los miembros de {dimension}: {error}"))?;
        if miembros.is_empty() {
            return Err(format!("la dimensión {dimension} no devolvió miembros del catálogo"));
        }
        guardados.insert(dimension.to_string(), miembros);
        cambiaron = true;
    }
    if cambiaron {
        if let Ok(texto) = serde_json::to_string(&guardados) {
            crate::cache::guardar(&nombre, &texto);
        }
    }
    Ok(guardados)
}

/// Lo leído de una vista: sus claves por servidor y si la lectura quedó completa.
pub struct LecturaDeVista {
    pub nombre: &'static str,
    pub datos: ClientesConClave,
}

/// Lee las tres vistas del mes.
#[allow(clippy::too_many_arguments)]
pub async fn leer_vistas(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
    identificador: &str,
    formato: Formato,
) -> Vec<Result<LecturaDeVista, String>> {
    let miembros = match miembros_de_filtros(http, direccion_api, token, identificador).await {
        Ok(miembros) => miembros,
        Err(error) => return VISTAS.iter().map(|_| Err(error.clone())).collect(),
    };
    // Las dos vistas de Refacción se verifican juntas (ver `leer_refacciones_juntas`); la de Clientes tiene su propia
    // caché y corre al mismo tiempo.
    let vistas = &VISTAS;
    let (clientes, refacciones) = tokio::join!(
        leer_una_vista(http, direccion_api, token, clave_del_cubo, dimension_de_servidor, desde, hasta, identificador, formato, &miembros, &vistas[0]),
        leer_refacciones_juntas(http, direccion_api, token, clave_del_cubo, dimension_de_servidor, desde, hasta, identificador, formato, &miembros)
    );
    let mut lecturas = vec![clientes];
    lecturas.extend(refacciones);
    lecturas
}

/// Las dos vistas de Refacción en una sola verificación de claves (ver `clientes_con_clave_de_vistas_con_tipo`). La
/// vista con SERVICIO es la que filtra por tipo de venta; la otra suma todos los tipos.
#[allow(clippy::too_many_arguments)]
async fn leer_refacciones_juntas(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
    identificador: &str,
    formato: Formato,
    miembros: &Miembros,
) -> Vec<Result<LecturaDeVista, String>> {
    let definicion_con = &VISTAS[1];
    let definicion_sin = &VISTAS[2];
    let con_tipo = match definicion_con.vista(miembros) {
        Ok(vista) => vista,
        Err(error) => return vec![Err(error.clone()), Err(error)],
    };
    let sin_tipo = match definicion_sin.vista(miembros) {
        Ok(vista) => vista,
        Err(error) => return vec![Err(error.clone()), Err(error)],
    };
    // Los tipos permitidos por descripción: en las filas la dimensión de tipo sale con su nombre, no con su clave.
    let claves_de_tipo = match claves_de_miembros(miembros, "tipo-venta-serv-most", definicion_con.tipos_de_venta) {
        Ok(claves) => claves,
        Err(error) => return vec![Err(error.clone()), Err(error)],
    };
    let tipos_permitidos: BTreeSet<String> = miembros
        .get("tipo-venta-serv-most")
        .map(|lista| {
            lista
                .iter()
                .filter(|(clave, _)| claves_de_tipo.contains(clave))
                .map(|(_, descripcion)| normalizar(descripcion))
                .collect()
        })
        .unwrap_or_default();

    match clientes_con_clave_de_vistas_con_tipo(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        desde,
        hasta,
        identificador,
        formato,
        &con_tipo,
        &sin_tipo,
        "tipo-venta-serv-most",
        &tipos_permitidos,
    )
    .await
    {
        Ok((con, sin)) => vec![
            Ok(LecturaDeVista { nombre: definicion_con.nombre, datos: con }),
            Ok(LecturaDeVista { nombre: definicion_sin.nombre, datos: sin }),
        ],
        Err(error) => vec![Err(error.clone()), Err(error)],
    }
}

/// Una vista: sus filtros se resuelven con los miembros del cubo y sus claves salen de `clientes_con_clave_de_vista`.
#[allow(clippy::too_many_arguments)]
async fn leer_una_vista(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
    identificador: &str,
    formato: Formato,
    miembros: &Miembros,
    definicion: &DefinicionDeVista,
) -> Result<LecturaDeVista, String> {
    let vista = definicion.vista(miembros)?;
    let datos = clientes_con_clave_de_vista(
        http, direccion_api, token, clave_del_cubo, dimension_de_servidor, desde, hasta, identificador, formato, &vista,
    )
    .await?;
    Ok(LecturaDeVista { nombre: definicion.nombre, datos })
}

/// Califica cada vista con la regla de Venta Autos y junta el resultado por servidor.
pub fn prefijos_de_servicio(lecturas: &[LecturaDeVista], formato: Formato, dms_de: &BTreeMap<String, String>) -> Veredicto {
    let por_vista: Vec<(&str, Veredicto)> =
        lecturas.iter().map(|l| (l.nombre, prefijos(&l.datos.filas, formato, dms_de))).collect();
    combinar(&por_vista, dms_de)
}

/// Junta los veredictos de las vistas: un servidor, una calificación, y el detalle por vista.
pub fn combinar(por_vista: &[(&str, Veredicto)], dms_de: &BTreeMap<String, String>) -> Veredicto {
    let mut servidores: BTreeMap<String, Vec<(&str, &ServidorPrefijos)>> = BTreeMap::new();
    for (nombre, veredicto) in por_vista {
        for servidor in veredicto.dms.iter().flat_map(|d| &d.servidores) {
            servidores.entry(servidor.servidor.clone()).or_default().push((nombre, servidor));
        }
    }

    let mut por_dms: BTreeMap<String, Vec<ServidorPrefijos>> = BTreeMap::new();
    for (servidor, vistas) in servidores {
        let con_nota: Vec<_> = vistas.iter().filter(|(_, s)| s.calificacion.is_some()).collect();
        let fallan: Vec<_> = con_nota.iter().filter(|(_, s)| !s.claves_sin_prefijo.is_empty()).collect();
        let calificacion = if con_nota.is_empty() {
            None
        } else if fallan.is_empty() {
            Some(CALIFICACION_MAXIMA)
        } else {
            Some(CALIFICACION_CON_FALLA)
        };

        let nota = match calificacion {
            None => format!("El servidor {servidor} queda sin nota: no tiene claves que evaluar en ninguna vista."),
            Some(c) if fallan.is_empty() => format!(
                "El servidor {servidor} sacó {c:.0}: las claves de todas sus vistas tienen prefijo ({}).",
                con_nota.iter().map(|(n, s)| format!("{n}: {}", s.clientes_evaluados)).collect::<Vec<_>>().join("; ")
            ),
            Some(c) => {
                let falla: Vec<String> = fallan
                    .iter()
                    .map(|(n, s)| format!("{n}: {} de {} claves sin prefijo ({})", s.claves_sin_prefijo.len(), s.clientes_evaluados, citar(&s.claves_sin_prefijo)))
                    .collect();
                let bien: Vec<String> = con_nota
                    .iter()
                    .filter(|(_, s)| s.claves_sin_prefijo.is_empty())
                    .map(|(n, s)| format!("{n} ({} claves)", s.clientes_evaluados))
                    .collect();
                let mut texto = format!("El servidor {servidor} sacó {c:.0} porque falla en: {}.", falla.join("; "));
                if !bien.is_empty() {
                    texto.push_str(&format!(" Sin problema en: {}.", bien.join("; ")));
                }
                texto
            }
        };

        let etiquetar = |extraer: fn(&ServidorPrefijos) -> &Vec<String>| -> Vec<String> {
            vistas.iter().flat_map(|(n, s)| extraer(s).iter().map(move |c| format!("{n}: {c}"))).collect()
        };
        let evaluados: usize = vistas.iter().map(|(_, s)| s.clientes_evaluados).sum();
        let dms = dms_de.get(&servidor).cloned().unwrap_or_else(|| SIN_DMS.to_string());
        por_dms.entry(dms).or_default().push(ServidorPrefijos {
            servidor,
            calificacion,
            clientes_evaluados: evaluados,
            filas_evaluadas: evaluados as i64,
            claves_evaluadas: etiquetar(|s| &s.claves_evaluadas),
            claves_sin_prefijo: etiquetar(|s| &s.claves_sin_prefijo),
            claves_con_advertencia: etiquetar(|s| &s.claves_con_advertencia),
            registros_na: etiquetar(|s| &s.registros_na),
            nota,
        });
    }

    let dms: Vec<DmsPrefijos> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let notas: Vec<f64> = servidores.iter().filter_map(|s| s.calificacion).collect();
            DmsPrefijos { dms: nombre, calificacion: promedio(&notas), servidores }
        })
        .collect();
    let notas: Vec<f64> = dms.iter().filter_map(|d| d.calificacion).collect();
    let calificacion = promedio(&notas);
    let total: usize = dms.iter().map(|d| d.servidores.len()).sum();
    let con_nota = dms.iter().flat_map(|d| &d.servidores).filter(|s| s.calificacion.is_some()).count();
    let con_falla = dms.iter().flat_map(|d| &d.servidores).filter(|s| !s.claves_sin_prefijo.is_empty()).count();
    let motivo = if con_nota == 0 {
        format!("Sin nota: ninguno de los {total} servidores tiene claves que evaluar.")
    } else if con_falla == 0 {
        format!("Los {con_nota} servidores tienen prefijo en las claves de las tres vistas.")
    } else {
        format!("{con_falla} de {con_nota} servidores sacaron {CALIFICACION_CON_FALLA:.0} por tener claves sin prefijo (el detalle dice en qué vista).")
    };
    Veredicto { calificacion, dms, motivo }
}

fn citar(claves: &[String]) -> String {
    let mut citadas: Vec<&str> = claves.iter().take(5).map(String::as_str).collect();
    if claves.len() > 5 {
        citadas.push("…");
    }
    citadas.join(", ")
}

fn promedio(valores: &[f64]) -> Option<f64> {
    if valores.is_empty() {
        return None;
    }
    Some(((valores.iter().sum::<f64>() / valores.len() as f64) * 100.0).round() / 100.0)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::venta_autos::prefijos_claves::FilaDeCliente;

    fn filas(servidor: &str, claves: &[&str]) -> Vec<FilaDeCliente> {
        claves
            .iter()
            .map(|c| FilaDeCliente { servidor: Some(servidor.into()), clave: Some(c.to_string()), advertencia: false })
            .collect()
    }

    fn dms() -> BTreeMap<String, String> {
        BTreeMap::from([("A".to_string(), "X".to_string())])
    }

    fn evaluar(vistas: &[(&'static str, Vec<FilaDeCliente>)]) -> Veredicto {
        let por_vista: Vec<(&str, Veredicto)> =
            vistas.iter().map(|(n, f)| (*n, prefijos(f, Formato::AlInicio, &dms()))).collect();
        combinar(&por_vista, &dms())
    }

    #[test]
    fn todas_las_vistas_con_prefijo_valen_diez() {
        let v = evaluar(&[("Clientes", filas("A", &["S1-100", "S1-200"])), ("Refacción", filas("A", &["13492295-00"]))]);
        assert_eq!(v.calificacion, Some(10.0));
    }

    #[test]
    fn una_vista_mala_y_otra_buena_dan_cinco_y_el_detalle_dice_cual_fallo() {
        let v = evaluar(&[
            ("Clientes", filas("A", &["S1-100"])),
            ("Refacción (SERVICIO)", filas("A", &["5/68565698AA", "S4-13780"])),
        ]);
        let a = &v.dms[0].servidores[0];
        assert_eq!(a.calificacion, Some(5.0));
        assert!(a.nota.contains("falla en: Refacción (SERVICIO): 1 de 2 claves sin prefijo (5/68565698AA)"), "{}", a.nota);
        assert!(a.nota.contains("Sin problema en: Clientes (1 claves)"), "{}", a.nota);
        assert_eq!(a.claves_sin_prefijo, vec!["Refacción (SERVICIO): 5/68565698AA".to_string()]);
    }

    #[test]
    fn una_clave_sin_guion_esta_mal() {
        let v = evaluar(&[("Clientes", filas("A", &["406571"]))]);
        assert_eq!(v.calificacion, Some(5.0));
    }

    #[test]
    fn sin_claves_en_ninguna_vista_queda_sin_nota() {
        let v = evaluar(&[("Clientes", vec![])]);
        assert_eq!(v.calificacion, None);
    }

    fn miembros() -> Miembros {
        BTreeMap::from([
            (
                "sub-tipo-venta".to_string(),
                vec![
                    ("HOJALATERIA".into(), "HOJALATERIA".into()),
                    ("Mano Obra".into(), "Mano Obra".into()),
                    ("Refacción".into(), "Refacción".into()),
                    ("Servicio".into(), "Servicio".into()),
                    ("TOT".into(), "TOT".into()),
                ],
            ),
            (
                "tipo-venta-serv-most".to_string(),
                vec![
                    ("Hojalatería".into(), "Hojalatería".into()),
                    ("REFACCIONES".into(), "REFACCIONES".into()),
                    ("Servicio".into(), "Servicio".into()),
                ],
            ),
        ])
    }

    #[test]
    fn son_tres_vistas_con_los_filtros_de_la_rubrica() {
        assert_eq!(VISTAS.len(), 3);
        assert_eq!(VISTAS[0].dimension, "clientes");
        assert_eq!(VISTAS[2].tipos_de_venta.len(), 0);
        let miembros = miembros();
        let filtros = VISTAS[0].vista(&miembros).expect("vista 1").filtros;
        assert_eq!(filtros.len(), 2);
        let subtipos: Vec<&str> = filtros[0]["values"].as_array().expect("valores").iter().filter_map(Value::as_str).collect();
        assert_eq!(subtipos, vec!["Mano Obra", "Refacción", "TOT"]);
        assert_eq!(filtros[0]["by"], "key");
        let vista2 = VISTAS[1].vista(&miembros).expect("vista 2");
        assert_eq!(vista2.filtros[0]["values"], json!(["Refacción"]));
        assert_eq!(vista2.filtros[1]["values"], json!(["Servicio"]));
        assert_eq!(VISTAS[2].vista(&miembros).expect("vista 3").filtros.len(), 1);
    }

    #[test]
    fn un_miembro_ausente_da_error_claro_con_los_disponibles() {
        let miembros = miembros();
        let error = claves_de_miembros(&miembros, "sub-tipo-venta", &["PINTURA"]).expect_err("no existe");
        assert!(error.contains("sub-tipo-venta"), "{error}");
        assert!(error.contains("PINTURA"), "{error}");
        assert!(error.contains("Refacción"), "{error}");
        // La clave real se encuentra aunque la descripción venga con acento.
        assert_eq!(
            claves_de_miembros(&miembros, "sub-tipo-venta", &["REFACCION"]).expect("refacción"),
            vec!["Refacción".to_string()]
        );
    }
}
