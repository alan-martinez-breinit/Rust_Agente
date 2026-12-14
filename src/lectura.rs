//! Lectura exacta de filas de `query.php`.
//!
//! Artus corta cada consulta en 5000 filas y lo avisa con `totalExact: false`. Una
//! lectura cortada deja fuera datos sin que se note, así que aquí se reparte:
//! 1. se pide el periodo completo;
//! 2. si Artus lo corta, se pide servidor por servidor (filtro por descripción);
//! 3. si un servidor sigue cortado, se pide día por día.
//!
//! Lo que aun así no cabe se marca como incompleto (`completa: false`) y no se
//! presenta como si estuviera completo.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::RwLock;

use chrono::NaiveDate;
use reqwest::{Client, StatusCode};
use reqwest::header::ACCEPT;
use serde_json::{Value, json};

use crate::artus::INDICADOR_DE_UNIDADES;
use crate::calendario::formato_iso;

const TAMANO_DE_PAGINA: u32 = 1000;
/// Páginas que se leen por consulta: 5 × 1000 = el tope de 5000 filas de Artus.
const MAXIMO_DE_PAGINAS: u32 = 5;
/// Clave del periodo «día».
const PERIODO_DIA: u8 = 1;
const REINTENTOS: u32 = 5;

/// Una fila: el valor de cada dimensión pedida (en orden) y las unidades.
#[derive(Debug, Clone)]
pub struct Fila {
    pub valores: Vec<Option<String>>,
    pub unidades: f64,
}

/// Resultado de leer un periodo: `completa` es falso si algo no cupo.
#[derive(Debug, Clone)]
pub struct Lectura {
    pub filas: Vec<Fila>,
    /// `false` si alguna parte llegó al tope de Artus y no se pudo repartir más.
    pub completa: bool,
}

/// Una consulta suelta: sus filas y si Artus la dio exacta.
struct Pagina {
    filas: Vec<Fila>,
    exacta: bool,
}

struct Consulta<'a> {
    http: &'a Client,
    direccion: String,
    token: &'a str,
    clave_del_cubo: i64,
}

/// Base temporal de la corrida: una sola lectura del mes con todas las dimensiones que usan los criterios.
/// Mientras está activa, [`leer_completa`] resuelve cada criterio desde aquí (sumando unidades por grupo) y no
/// vuelve a consultar Artus.
pub struct Extraccion {
    pub desde: NaiveDate,
    pub hasta: NaiveDate,
    /// Dimensiones tal como las tiene el cubo (slugs). La primera es la de servidor.
    pub dimensiones: Vec<String>,
    pub filas: Vec<Fila>,
    /// `false` si la lectura de Artus quedó incompleta.
    pub completa: bool,
}

static BASE_TEMPORAL: RwLock<Option<Extraccion>> = RwLock::new(None);

/// Hace una sola lectura del periodo con `dimensiones` (slugs del cubo) y la devuelve como base temporal.
pub async fn extraer_base(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimensiones: &[String],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<Extraccion, String> {
    let referencias: Vec<&str> = dimensiones.iter().map(String::as_str).collect();
    let lectura = leer_completa_en_red(http, direccion_api, token, clave_del_cubo, &referencias, desde, hasta).await?;
    Ok(Extraccion {
        desde,
        hasta,
        dimensiones: dimensiones.to_vec(),
        filas: lectura.filas,
        completa: lectura.completa,
    })
}

/// Deja activa la base temporal de la corrida.
pub fn activar_base(extraccion: Extraccion) {
    if let Ok(mut base) = BASE_TEMPORAL.write() {
        *base = Some(extraccion);
    }
}

/// Quita la base temporal. Se llama al empezar cada cliente, para no usar datos de otro.
pub fn desactivar_base() {
    if let Ok(mut base) = BASE_TEMPORAL.write() {
        *base = None;
    }
}

/// Lee `dimensiones` entre `desde` y `hasta`. Si la base temporal cubre ese periodo y esas dimensiones, la lectura
/// sale de ella (sin consultar Artus); si no, se consulta a Artus como antes.
pub async fn leer_completa(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimensiones: &[&str],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<Lectura, String> {
    if let Some(lectura) = leer_desde_base(dimensiones, desde, hasta) {
        return Ok(lectura);
    }
    leer_completa_en_red(http, direccion_api, token, clave_del_cubo, dimensiones, desde, hasta).await
}

/// Proyecta la base temporal a `dimensiones` (en ese orden), sumando las unidades de cada grupo. `None` si la base
/// no cubre el periodo o si falta alguna dimensión.
fn leer_desde_base(dimensiones: &[&str], desde: NaiveDate, hasta: NaiveDate) -> Option<Lectura> {
    let base = BASE_TEMPORAL.read().ok()?;
    let base = base.as_ref()?;
    if base.desde != desde || base.hasta != hasta {
        return None;
    }
    let slugs: Vec<String> = dimensiones.iter().map(|d| crate::artus::slug_en_cubo(d)).collect();
    let posiciones: Vec<usize> = slugs
        .iter()
        .map(|slug| base.dimensiones.iter().position(|existente| existente == slug))
        .collect::<Option<_>>()?;
    let mut grupos: BTreeMap<Vec<Option<String>>, f64> = BTreeMap::new();
    for fila in &base.filas {
        let clave: Vec<Option<String>> = posiciones.iter().map(|&p| fila.valores[p].clone()).collect();
        *grupos.entry(clave).or_insert(0.0) += fila.unidades;
    }
    Some(Lectura {
        filas: grupos
            .into_iter()
            .map(|(valores, unidades)| Fila { valores, unidades })
            .collect(),
        completa: base.completa,
    })
}

/// Lee `dimensiones` entre `desde` y `hasta`. La primera dimensión debe ser la de
/// servidor: es la que se usa para repartir la lectura cuando Artus la corta.
pub async fn leer_completa_en_red(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimensiones: &[&str],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<Lectura, String> {
    let consulta = Consulta {
        http,
        direccion: format!("{}/query.php", direccion_api.trim_end_matches('/')),
        token,
        clave_del_cubo,
    };

    // 1. El periodo completo.
    let completo = consulta.leer(dimensiones, &[], desde, hasta).await?;
    if completo.exacta {
        return Ok(Lectura {
            filas: completo.filas,
            completa: true,
        });
    }

    // 2. Artus lo cortó: se reparte por servidor.
    let servidores = consulta.leer(&dimensiones[..1], &[], desde, hasta).await?;
    let nombres: BTreeSet<String> = servidores
        .filas
        .iter()
        .filter_map(|fila| fila.valores.first().cloned().flatten())
        .collect();

    let mut filas = Vec::new();
    let mut completa = servidores.exacta;
    for nombre in nombres {
        let filtro = [filtro_de_servidor(dimensiones[0], &nombre)];
        match consulta.leer(dimensiones, &filtro, desde, hasta).await {
            Ok(del_servidor) => {
                if del_servidor.exacta {
                    filas.extend(del_servidor.filas);
                    continue;
                }
                // 3. Ese servidor sigue cortado: día por día.
                let mut dia = desde;
                while dia <= hasta {
                    match consulta.leer(dimensiones, &filtro, dia, dia).await {
                        Ok(del_dia) => {
                            if !del_dia.exacta {
                                completa = false;
                            }
                            filas.extend(del_dia.filas);
                        }
                        Err(_) => completa = false,
                    }
                    dia = dia.succ_opt().ok_or("fecha fuera de rango")?;
                }
            }
            // Un nombre que el filtro rechaza o una falla puntual: se marca incompleto.
            Err(_) => completa = false,
        }
    }

    Ok(Lectura { filas, completa })
}

/// Una sola consulta con los filtros ya armados (por ejemplo, una clave de cliente): sus filas y si Artus la dio
/// exacta. Sirve para consultas que traen pocas filas; no reparte la lectura.
pub async fn leer_filtrada(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimensiones: &[&str],
    filtros: &[Value],
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<Lectura, String> {
    let consulta = Consulta {
        http,
        direccion: format!("{}/query.php", direccion_api.trim_end_matches('/')),
        token,
        clave_del_cubo,
    };
    let pagina = consulta.leer(dimensiones, filtros, desde, hasta).await?;
    Ok(Lectura {
        filas: pagina.filas,
        completa: pagina.exacta,
    })
}

/// Filtro estructurado de Artus: la dimensión de servidor igual a ese nombre exacto.
fn filtro_de_servidor(dimension: &str, nombre: &str) -> Value {
    json!({ "dimension": dimension, "values": [nombre], "by": "description" })
}

impl Consulta<'_> {
    async fn leer(
        &self,
        dimensiones: &[&str],
        filtros: &[Value],
        desde: NaiveDate,
        hasta: NaiveDate,
    ) -> Result<Pagina, String> {
        let inicio = formato_iso(desde);
        let fin = formato_iso(hasta);
        // Cada cubo nombra algunas dimensiones distinto (p. ej. «compania» o «nuevo-usado»): se usa el nombre del cubo.
        let nombres_en_cubo: Vec<String> = dimensiones.iter().map(|d| crate::artus::slug_en_cubo(d)).collect();
        let dimensiones: Vec<&str> = nombres_en_cubo.iter().map(String::as_str).collect();
        let mut filas = Vec::new();
        let mut pagina = 1u32;
        let mut exacta = true;

        loop {
            let mut cuerpo = json!({
                "cubeKey": self.clave_del_cubo,
                "dimensions": dimensiones,
                "indicators": [INDICADOR_DE_UNIDADES],
                "period": { "key": PERIODO_DIA, "start": inicio, "end": fin },
                "pageSize": TAMANO_DE_PAGINA,
                "currentPage": pagina,
            });
            if !filtros.is_empty() {
                cuerpo["filters"] = json!(filtros);
            }
            let carga = self.pedir(&cuerpo).await?;

            let columnas: Vec<&str> = carga
                .pointer("/payload/columns")
                .and_then(Value::as_array)
                .map(|cols| cols.iter().filter_map(|c| c.get("slug").and_then(Value::as_str)).collect())
                .unwrap_or_default();
            let posicion = |nombre: &str| {
                columnas
                    .iter()
                    .position(|c| *c == nombre)
                    .ok_or_else(|| format!("la respuesta no trae la columna «{nombre}»"))
            };
            let posiciones: Vec<usize> = dimensiones.iter().map(|d| posicion(d)).collect::<Result<_, _>>()?;
            let pos_unidades = posicion(INDICADOR_DE_UNIDADES)?;

            for fila in carga.pointer("/payload/rows").and_then(Value::as_array).into_iter().flatten() {
                filas.push(Fila {
                    valores: posiciones.iter().map(|&p| valor_de(fila.get(p))).collect(),
                    unidades: unidades_de(fila.get(pos_unidades)),
                });
            }

            let info = carga.pointer("/payload/infoPagination");
            let total_de_paginas = info
                .and_then(|i| i.get("totalPages"))
                .and_then(Value::as_u64)
                .unwrap_or(1) as u32;
            let es_exacto = info
                .and_then(|i| i.get("totalExact"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !es_exacto || total_de_paginas > MAXIMO_DE_PAGINAS {
                exacta = false;
            }
            if pagina >= total_de_paginas || pagina >= MAXIMO_DE_PAGINAS {
                break;
            }
            pagina += 1;
        }

        Ok(Pagina { filas, exacta })
    }

    /// POST con pausa y reintentos ante 429 (demasiadas peticiones).
    async fn pedir(&self, cuerpo: &Value) -> Result<Value, String> {
        for intento in 1..=REINTENTOS {
            crate::red::pausa().await;
            let respuesta = self
                .http
                .post(&self.direccion)
                .bearer_auth(self.token)
                .header(ACCEPT, "application/json")
                .json(cuerpo)
                .send()
                .await
                .map_err(|error| format!("error de red en la consulta: {error}"))?;

            let estado = respuesta.status();
            if estado == StatusCode::TOO_MANY_REQUESTS && intento < REINTENTOS {
                std::thread::sleep(std::time::Duration::from_secs(u64::from(3 * intento)));
                continue;
            }
            if !estado.is_success() {
                let texto = respuesta.text().await.unwrap_or_default();
                return Err(format!("consulta {estado}: {}", recortar(&texto)));
            }
            return respuesta
                .json::<Value>()
                .await
                .map_err(|error| format!("respuesta de la consulta con formato inválido: {error}"));
        }
        Err("la consulta siguió recibiendo 429 tras los reintentos".to_string())
    }
}

/// Valor de una celda: nulo o vacío es `None`; un número llega como texto.
pub fn valor_de(valor: Option<&Value>) -> Option<String> {
    match valor? {
        Value::Null => None,
        Value::String(texto) => {
            let limpio = texto.trim();
            if limpio.is_empty() { None } else { Some(limpio.to_string()) }
        }
        otro => Some(otro.to_string()),
    }
}

/// Unidades: número o texto numérico; nulo o ilegible cuenta como 0.
fn unidades_de(valor: Option<&Value>) -> f64 {
    match valor {
        Some(Value::Number(numero)) => numero.as_f64().unwrap_or(0.0),
        Some(Value::String(texto)) => texto.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn recortar(texto: &str) -> String {
    let texto = texto.trim();
    if texto.chars().count() > 200 {
        let corto: String = texto.chars().take(200).collect();
        format!("{corto}…")
    } else {
        texto.to_string()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_base_temporal_suma_las_unidades_al_proyectar_y_no_resuelve_lo_que_no_cubre() {
        let mes = NaiveDate::from_ymd_opt(2026, 12, 1).expect("fecha");
        let hoy = NaiveDate::from_ymd_opt(2026, 12, 14).expect("fecha");
        activar_base(Extraccion {
            desde: mes,
            hasta: hoy,
            dimensiones: vec!["servidor".to_string(), "vin".to_string()],
            filas: vec![
                Fila { valores: vec![Some("A".to_string()), Some("v1".to_string())], unidades: 1.0 },
                Fila { valores: vec![Some("A".to_string()), Some("v1".to_string())], unidades: -1.0 },
                Fila { valores: vec![Some("A".to_string()), Some("v2".to_string())], unidades: 2.0 },
            ],
            completa: true,
        });
        // Proyectar a servidor suma los grupos de cada VIN: +1 −1 +2 => 2 para A.
        let lectura = leer_desde_base(&["servidor"], mes, hoy).expect("la base cubre el periodo");
        assert_eq!(lectura.filas.len(), 1);
        assert_eq!(lectura.filas[0].unidades, 2.0);
        assert!(lectura.completa);
        // Otro periodo, o una dimensión que la base no trae, no se resuelve desde aquí.
        assert!(leer_desde_base(&["servidor"], mes, mes).is_none());
        assert!(leer_desde_base(&["clientes"], mes, hoy).is_none());
        desactivar_base();
    }

    #[test]
    fn el_filtro_de_servidor_usa_la_descripcion_exacta() {
        let filtro = filtro_de_servidor("servidor", "BMW Interlomas");
        assert_eq!(filtro["dimension"], "servidor");
        assert_eq!(filtro["values"][0], "BMW Interlomas");
        assert_eq!(filtro["by"], "description");
    }

    #[test]
    fn un_valor_nulo_o_vacio_no_cuenta_como_texto() {
        assert_eq!(valor_de(Some(&Value::Null)), None);
        assert_eq!(valor_de(Some(&Value::from("   "))), None);
        assert_eq!(valor_de(Some(&Value::from(" BMW "))), Some("BMW".to_string()));
        assert_eq!(valor_de(Some(&Value::from(7))), Some("7".to_string()));
        assert_eq!(valor_de(None), None);
    }

    /// Validación contra Artus, solo lectura: la lectura de 9 dimensiones (que Artus
    /// corta en 5000 filas) debe salir completa, y sus valores deben coincidir con los
    /// de la lectura exacta de 6 dimensiones. Se corre a mano:
    /// `cargo test validar_lectura_completa -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn validar_lectura_completa_contra_artus() {
        use std::collections::BTreeSet;

        dotenvy::dotenv().ok();
        let cliente = crate::auth::credenciales_desde_el_entorno()
            .into_iter()
            .find(|c| c.identificador == "CONTINENTAL")
            .expect("CONTINENTAL en el .env");
        let http = Client::builder().build().expect("cliente http");
        let token = cliente.iniciar_sesion(&http).await.expect("token");
        let esquema = crate::artus::esquema_venta_autos(&http, &cliente.direccion_api, &token)
            .await
            .expect("esquema")
            .expect("cubo Venta Autos");
        let servidor = esquema.dimension_de_servidor().expect("dimensión de servidor").to_string();
        let hoy = crate::calendario::hoy_en_mexico();
        let desde = crate::venta_autos::homologacion::datos::primer_dia_del_mes(hoy);

        let seis = [servidor.as_str(), "companias", "sucursal", "tipo-de-vehiculo", "version", "tipo-de-venta", "marca-sucursal"];
        let nueve = [
            servidor.as_str(),
            "companias",
            "sucursal",
            "clientes",
            "tipo-de-vehiculo",
            "version",
            "nuevousado",
            "marca-sucursal",
            "tipo-de-venta",
        ];

        let antes = crate::red::peticiones();
        let de_seis = leer_completa(&http, &cliente.direccion_api, &token, esquema.clave, &seis, desde, hoy)
            .await
            .expect("6 dimensiones");
        let tras_seis = crate::red::peticiones();
        let de_nueve = leer_completa(&http, &cliente.direccion_api, &token, esquema.clave, &nueve, desde, hoy)
            .await
            .expect("9 dimensiones");
        let tras_nueve = crate::red::peticiones();

        println!("6 dimensiones: {} filas, completa={}, {} peticiones", de_seis.filas.len(), de_seis.completa, tras_seis - antes);
        println!("9 dimensiones: {} filas, completa={}, {} peticiones", de_nueve.filas.len(), de_nueve.completa, tras_nueve - tras_seis);

        // Valores por servidor y dimensión compartida (posiciones de `seis` dentro de `nueve`).
        let posiciones_en_nueve = [0usize, 1, 2, 4, 5, 8, 7];
        let mut desiguales = 0usize;
        for (i, &p) in posiciones_en_nueve.iter().enumerate().skip(1) {
            let a: BTreeSet<(Option<String>, Option<String>)> =
                de_seis.filas.iter().map(|f| (f.valores[0].clone(), f.valores[i].clone())).collect();
            let b: BTreeSet<(Option<String>, Option<String>)> =
                de_nueve.filas.iter().map(|f| (f.valores[0].clone(), f.valores[p].clone())).collect();
            if a != b {
                desiguales += 1;
                println!("  dimensión {} difiere: {} contra {} pares servidor-valor", seis[i], a.len(), b.len());
            }
        }
        println!("dimensiones con diferencias: {desiguales} de 6");
        assert!(de_nueve.completa, "la lectura de 9 dimensiones debería salir completa");
        assert_eq!(desiguales, 0, "las dimensiones compartidas deben coincidir");
    }

    #[test]
    fn las_unidades_se_leen_como_numero_o_texto() {
        assert_eq!(unidades_de(Some(&Value::from(2))), 2.0);
        assert_eq!(unidades_de(Some(&Value::from("1.5"))), 1.5);
        assert_eq!(unidades_de(Some(&Value::Null)), 0.0);
        assert_eq!(unidades_de(None), 0.0);
    }
}
