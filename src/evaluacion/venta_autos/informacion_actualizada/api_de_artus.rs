//! Llamadas a la API de Artus del propio cliente para el Criterio 1.
//!
//! Única responsabilidad: hablar con `GET /schema.php` (qué dimensiones e
//! indicadores expone el cubo) y con `POST /query.php` (los servidores y sus
//! días con unidades vendidas netas), y devolver datos ya deserializados. No
//! decide calificaciones ni escribe archivos.
//!
//! Todo se pide por identificador corto (`slug`) y no por clave numérica: las
//! claves cambian entre repositorios, los identificadores no.

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use reqwest::Client;
use reqwest::StatusCode;
use reqwest::header::ACCEPT;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::calendario::formatear_dia;

/// Cubo evaluado, por su identificador corto.
const CUBO_DE_VENTA_AUTOS: &str = "venta-autos";
/// Dimensión de fecha: el `date_key` del cubo.
pub(crate) const DIMENSION_DEL_DIA: &str = "dia";
/// Indicador de unidades vendidas netas (el que exige el criterio).
pub(crate) const INDICADOR_DE_UNIDADES_VENDIDAS: &str = "uds-vendidas";
/// Nombres con los que el cubo expone al servidor (Company), según el repositorio.
pub(crate) const CANDIDATOS_DE_SERVIDOR: [&str; 3] = ["servidor", "company", "servidores"];
/// Clave del periodo «día» en `$ComPeriods` del repositorio.
const CLAVE_DEL_PERIODO_DIA: u8 = 1;
/// Máximo que acepta `pageSize` en `query.php`.
const TAMANO_DE_PAGINA: u32 = 1000;
/// Tope de páginas: si un cliente lo supera, es un error, no un corte silencioso.
const MAXIMO_DE_PAGINAS: u32 = 40;

/// Respuesta de `POST /query.php`.
#[derive(Deserialize)]
struct RespuestaDeLaConsulta {
    payload: CargaDeLaConsulta,
}

#[derive(Deserialize)]
struct CargaDeLaConsulta {
    #[serde(default, rename = "columns")]
    columnas: Vec<ColumnaDeLaConsulta>,
    #[serde(default, rename = "rows")]
    filas: Vec<Vec<Value>>,
    #[serde(default, rename = "infoPagination")]
    info_de_la_paginacion: InfoDeLaPaginacion,
}

#[derive(Deserialize, Default)]
struct InfoDeLaPaginacion {
    #[serde(default, rename = "totalPages")]
    total_de_paginas: u32,
}

#[derive(Deserialize)]
struct ColumnaDeLaConsulta {
    #[serde(default, rename = "slug")]
    identificador: String,
}

/// Respuesta de `GET /schema.php?cube=...`.
#[derive(Deserialize)]
struct RespuestaDelEsquema {
    payload: CargaDelEsquema,
}

#[derive(Deserialize)]
struct CargaDelEsquema {
    #[serde(default, rename = "cubes")]
    cubos: Vec<EsquemaDelCubo>,
}

/// Un cubo del esquema, con sus dimensiones e indicadores.
#[derive(Deserialize)]
pub(crate) struct EsquemaDelCubo {
    #[serde(default, rename = "key")]
    pub(crate) clave: i64,
    #[serde(default, rename = "name")]
    pub(crate) nombre: String,
    #[serde(default, rename = "dimensions")]
    pub(crate) dimensiones: Vec<MiembroDelCubo>,
    #[serde(default, rename = "indicators")]
    pub(crate) indicadores: Vec<MiembroDelCubo>,
}

impl EsquemaDelCubo {
    /// Identificador de la dimensión de servidor, sea `servidor`, `company` u
    /// otro nombre equivalente. Se prueban en ese orden.
    pub(crate) fn dimension_de_servidor(&self) -> Option<&str> {
        CANDIDATOS_DE_SERVIDOR.iter().find_map(|candidato| {
            self.dimensiones
                .iter()
                .find(|dimension| dimension.identificador == *candidato)
                .map(|dimension| dimension.identificador.as_str())
        })
    }

    pub(crate) fn tiene_la_dimension_del_dia(&self) -> bool {
        self.dimensiones
            .iter()
            .any(|dimension| dimension.identificador == DIMENSION_DEL_DIA)
    }

    pub(crate) fn tiene_el_indicador_de_unidades_vendidas(&self) -> bool {
        self.indicadores
            .iter()
            .any(|indicador| indicador.identificador == INDICADOR_DE_UNIDADES_VENDIDAS)
    }
}

/// Una dimensión o un indicador del cubo.
#[derive(Deserialize)]
pub(crate) struct MiembroDelCubo {
    #[serde(default, rename = "slug")]
    pub(crate) identificador: String,
}

impl MiembroDelCubo {
    #[cfg(test)]
    pub(crate) fn nuevo(identificador: &str) -> Self {
        Self {
            identificador: identificador.to_string(),
        }
    }
}

/// Un servidor del cubo con los días (`date_key`) en los que reportó unidades.
#[derive(Debug)]
pub(crate) struct ServidorObservado {
    pub(crate) servidor: String,
    /// Días con datos, en orden cronológico y sin repetir.
    pub(crate) dias: Vec<String>,
}

/// Petición de `POST /query.php`. `dimensions` y `period` son cadenas del
/// protocolo: se conservan tal cual.
#[derive(Serialize)]
struct Consulta<'a> {
    #[serde(rename = "cubeKey")]
    clave_del_cubo: i64,
    #[serde(rename = "dimensions")]
    dimensiones: Vec<&'a str>,
    #[serde(rename = "indicators")]
    indicadores: Vec<&'a str>,
    #[serde(rename = "period")]
    periodo: PeriodoDeLaConsulta<'a>,
    #[serde(rename = "pageSize")]
    tamano_de_pagina: u32,
    #[serde(rename = "currentPage")]
    pagina_actual: u32,
}

#[derive(Serialize)]
struct PeriodoDeLaConsulta<'a> {
    #[serde(rename = "key")]
    clave: u8,
    #[serde(rename = "start")]
    inicio: &'a str,
    #[serde(rename = "end")]
    fin: &'a str,
}

/// Esquema del cubo «Venta Autos». Devuelve `None` si el repositorio no lo tiene.
pub(crate) async fn esquema_del_cubo(
    cliente_http: &Client,
    direccion_api: &str,
    token_de_acceso: &str,
) -> Result<Option<EsquemaDelCubo>, String> {
    let direccion = format!(
        "{}/schema.php?cube={CUBO_DE_VENTA_AUTOS}",
        direccion_api.trim_end_matches('/')
    );

    let respuesta = cliente_http
        .get(&direccion)
        .bearer_auth(token_de_acceso)
        .header(ACCEPT, "application/json")
        .send()
        .await
        .map_err(|error| format!("Error de red en el esquema ({direccion}): {error}"))?;

    let estado = respuesta.status();
    // El repositorio no tiene ese cubo: no es un fallo, simplemente no aplica.
    if estado == StatusCode::BAD_REQUEST || estado == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !estado.is_success() {
        let cuerpo = respuesta.text().await.unwrap_or_default();
        return Err(format!("Esquema {estado}: {}", recortar(&cuerpo)));
    }

    let esquema: RespuestaDelEsquema = respuesta
        .json()
        .await
        .map_err(|error| format!("Respuesta del esquema con formato inválido: {error}"))?;

    Ok(esquema.payload.cubos.into_iter().next())
}

/// Consulta paginada de servidores y días con unidades vendidas netas dentro de
/// la ventana [`desde`, `hasta`].
pub(crate) async fn consultar_servidores_y_dias(
    cliente_http: &Client,
    direccion_api: &str,
    token_de_acceso: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<Vec<ServidorObservado>, String> {
    let direccion = format!("{}/query.php", direccion_api.trim_end_matches('/'));
    let desde = formatear_dia(desde);
    let hasta = formatear_dia(hasta);

    let mut dias_por_servidor: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut pagina_actual = 1;

    loop {
        let consulta = Consulta {
            clave_del_cubo,
            dimensiones: vec![dimension_de_servidor, DIMENSION_DEL_DIA],
            indicadores: vec![INDICADOR_DE_UNIDADES_VENDIDAS],
            periodo: PeriodoDeLaConsulta {
                clave: CLAVE_DEL_PERIODO_DIA,
                inicio: &desde,
                fin: &hasta,
            },
            tamano_de_pagina: TAMANO_DE_PAGINA,
            pagina_actual,
        };

        let respuesta = cliente_http
            .post(&direccion)
            .bearer_auth(token_de_acceso)
            .header(ACCEPT, "application/json")
            .json(&consulta)
            .send()
            .await
            .map_err(|error| format!("Error de red en la consulta ({direccion}): {error}"))?;

        let estado = respuesta.status();
        if !estado.is_success() {
            let cuerpo = respuesta.text().await.unwrap_or_default();
            return Err(format!("Consulta {estado}: {}", recortar(&cuerpo)));
        }

        let carga: RespuestaDeLaConsulta = respuesta
            .json()
            .await
            .map_err(|error| format!("Respuesta de la consulta con formato inválido: {error}"))?;

        let posicion_del_servidor =
            posicion_de_la_columna(&carga.payload.columnas, dimension_de_servidor)?;
        let posicion_del_dia = posicion_de_la_columna(&carga.payload.columnas, DIMENSION_DEL_DIA)?;

        for fila in &carga.payload.filas {
            let Some(servidor) = texto_de_la_fila(fila, posicion_del_servidor) else {
                continue;
            };
            let Some(dia) = texto_de_la_fila(fila, posicion_del_dia) else {
                continue;
            };
            dias_por_servidor
                .entry(servidor.to_string())
                .or_default()
                .insert(dia.to_string());
        }

        let total_de_paginas = carga.payload.info_de_la_paginacion.total_de_paginas;
        if total_de_paginas > MAXIMO_DE_PAGINAS {
            return Err(format!(
                "La consulta devuelve {total_de_paginas} páginas y el tope es {MAXIMO_DE_PAGINAS}: no se puede garantizar que no falten servidores."
            ));
        }
        if pagina_actual >= total_de_paginas {
            break;
        }
        pagina_actual += 1;
    }

    Ok(dias_por_servidor
        .into_iter()
        .map(|(servidor, dias)| ServidorObservado {
            servidor,
            dias: dias.into_iter().collect(),
        })
        .collect())
}

/// Une dos lecturas de la misma ventana: por servidor, la unión de sus días.
///
/// Sirve para la lectura de confirmación: Artus puede atender con una réplica
/// atrasada y devolver menos días de los que ya existen. Uniendo, un dato viejo
/// no puede borrar uno nuevo; un servidor realmente atrasado sigue atrasado en
/// las dos lecturas y su `date_key` no se mueve.
pub(crate) fn combinar_observaciones(
    una: &[ServidorObservado],
    otra: &[ServidorObservado],
) -> Vec<ServidorObservado> {
    let mut dias_por_servidor: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for lectura in [una, otra] {
        for observado in lectura {
            dias_por_servidor
                .entry(observado.servidor.clone())
                .or_default()
                .extend(observado.dias.iter().cloned());
        }
    }

    dias_por_servidor
        .into_iter()
        .map(|(servidor, dias)| ServidorObservado {
            servidor,
            dias: dias.into_iter().collect(),
        })
        .collect()
}

/// Posición de la columna con ese identificador dentro de `columns[]`.
fn posicion_de_la_columna(
    columnas: &[ColumnaDeLaConsulta],
    identificador: &str,
) -> Result<usize, String> {
    columnas
        .iter()
        .position(|columna| columna.identificador == identificador)
        .ok_or_else(|| {
            let devueltas: Vec<&str> = columnas
                .iter()
                .map(|columna| columna.identificador.as_str())
                .collect();
            format!(
                "La respuesta no trae la columna «{identificador}»; trae: {}.",
                devueltas.join(", ")
            )
        })
}

/// Valor de texto de una fila, alineado por posición con `columns[]`.
fn texto_de_la_fila(fila: &[Value], posicion: usize) -> Option<&str> {
    fila.get(posicion)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|texto| !texto.is_empty())
}

fn recortar(texto: &str) -> String {
    let texto = texto.trim();
    if texto.chars().count() > 200 {
        let recortado: String = texto.chars().take(200).collect();
        format!("{recortado}…")
    } else {
        texto.to_string()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn cubo(dimensiones: &[&str], indicadores: &[&str]) -> EsquemaDelCubo {
        EsquemaDelCubo {
            clave: 30003,
            nombre: "Venta Autos".to_string(),
            dimensiones: dimensiones
                .iter()
                .map(|identificador| MiembroDelCubo::nuevo(identificador))
                .collect(),
            indicadores: indicadores
                .iter()
                .map(|identificador| MiembroDelCubo::nuevo(identificador))
                .collect(),
        }
    }

    #[test]
    fn resuelve_servidor_y_cae_a_company() {
        let con_servidor = cubo(&["dia", "servidor", "sucursal"], &["uds-vendidas"]);
        assert_eq!(con_servidor.dimension_de_servidor(), Some("servidor"));

        let con_company = cubo(&["dia", "company", "sucursal"], &["uds-vendidas"]);
        assert_eq!(con_company.dimension_de_servidor(), Some("company"));

        let sin_servidor = cubo(&["dia", "sucursal"], &["uds-vendidas"]);
        assert_eq!(sin_servidor.dimension_de_servidor(), None);
    }

    #[test]
    fn reconoce_la_dimension_del_dia_y_el_indicador_de_unidades() {
        let completo = cubo(&["servidor", "dia"], &["uds-vendidas", "vta-neta"]);
        assert!(completo.tiene_la_dimension_del_dia());
        assert!(completo.tiene_el_indicador_de_unidades_vendidas());

        let incompleto = cubo(&["servidor"], &["vta-neta"]);
        assert!(!incompleto.tiene_la_dimension_del_dia());
        assert!(!incompleto.tiene_el_indicador_de_unidades_vendidas());
    }

    #[test]
    fn la_fila_se_lee_por_posicion() {
        let columnas = vec![
            ColumnaDeLaConsulta {
                identificador: "servidor".to_string(),
            },
            ColumnaDeLaConsulta {
                identificador: "dia".to_string(),
            },
        ];
        assert_eq!(posicion_de_la_columna(&columnas, "dia"), Ok(1));

        let fila = vec![
            Value::from("Quiter"),
            Value::from("2026/12/07"),
            Value::from(112),
        ];
        assert_eq!(texto_de_la_fila(&fila, 0), Some("Quiter"));
        assert_eq!(texto_de_la_fila(&fila, 1), Some("2026/12/07"));
        assert_eq!(texto_de_la_fila(&fila, 2), None);
    }

    #[test]
    fn al_combinar_dos_lecturas_se_queda_la_union_de_los_dias() {
        let atrasada = vec![ServidorObservado {
            servidor: "DELRIO MATRIZ".to_string(),
            dias: vec!["2026/11/28".to_string(), "2026/11/30".to_string()],
        }];
        let al_dia = vec![
            ServidorObservado {
                servidor: "DELRIO MATRIZ".to_string(),
                dias: vec!["2026/12/07".to_string()],
            },
            ServidorObservado {
                servidor: "CABSA".to_string(),
                dias: vec!["2026/12/07".to_string()],
            },
        ];

        let combinadas = combinar_observaciones(&atrasada, &al_dia);

        assert_eq!(combinadas.len(), 2);
        assert_eq!(combinadas[0].servidor, "CABSA");
        assert_eq!(combinadas[1].servidor, "DELRIO MATRIZ");
        assert_eq!(
            combinadas[1].dias,
            vec![
                "2026/11/28".to_string(),
                "2026/11/30".to_string(),
                "2026/12/07".to_string()
            ]
        );
    }

    #[test]
    fn combinar_no_borra_dias_cuando_la_segunda_lectura_viene_vacia() {
        let una = vec![ServidorObservado {
            servidor: "Quiter".to_string(),
            dias: vec!["2026/12/05".to_string()],
        }];

        let combinadas = combinar_observaciones(&una, &[]);

        assert_eq!(combinadas.len(), 1);
        assert_eq!(combinadas[0].dias, vec!["2026/12/05".to_string()]);
    }

    #[test]
    fn avisa_cuando_falta_la_columna() {
        let columnas = vec![ColumnaDeLaConsulta {
            identificador: "servidor".to_string(),
        }];
        let error = posicion_de_la_columna(&columnas, "dia").expect_err("falta la columna");
        assert!(error.contains("dia"));
        assert!(error.contains("servidor"));
    }
}
