//! Envío de la evaluación de un cubo al backend DCA: `POST /api/load-evaluations/agent`.
//!
//! El cuerpo es el mismo JSON que se guarda en `evaluaciones/`, más `cuenta` (la cuenta del
//! backend a la que se resolvió el cliente). El backend es idempotente: la llave es
//! día evaluado + cliente + cubo, así que reenviar un cubo lo actualiza, no lo duplica.
//! La ruta pide un usuario administrador o superadministrador.

use std::env;
use std::time::Duration;

use reqwest::Client;
use reqwest::StatusCode;
use reqwest::header::{ACCEPT, COOKIE};
use serde::{Deserialize, Serialize};

use super::{SesionDelBackend, recortar};
use crate::salida::CuboDelArchivo;

/// Ruta del backend que recibe las evaluaciones del agente.
const RUTA_DE_EVALUACIONES: &str = "/api/load-evaluations/agent";
/// El JSON de un cubo puede pesar cientos de KB (el detalle por campo); se da tiempo de sobra.
const TIEMPO_MAXIMO_DEL_ENVIO: Duration = Duration::from_secs(120);
/// `ENVIAR_EVALUACIONES=no` (o `0`, `false`) deja la evaluación solo en el archivo JSON.
const VARIABLE_DE_ENVIO: &str = "ENVIAR_EVALUACIONES";

/// Lo que se manda: el cliente tal como lo conoce el agente, la cuenta del backend si se
/// resolvió, y el cubo con sus criterios.
#[derive(Serialize)]
struct Solicitud<'a, T: Serialize> {
    cliente: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    cuenta: Option<&'a str>,
    cubo: &'a T,
}

/// El cubo tal como se manda: **con** los criterios sin nota (`calificacion: null`). Su motivo («Sin servidores con filas en el
/// mes en curso…») es lo que explica en la pantalla por qué un criterio salió sin calificación. El backend los guarda sin nota
/// y con su motivo (antes exigía un número en cada criterio y por eso se descartaban aquí).
pub fn cubo_para_enviar(cubo: &CuboDelArchivo) -> Result<serde_json::Value, String> {
    serde_json::to_value(cubo).map_err(|e| format!("no se pudo preparar el cubo: {e}"))
}

/// Lo que responde el backend (`201` si creó alguna evaluación, `200` si todas ya existían y las actualizó).
/// El backend guarda **una evaluación por DMS** del cubo (las columnas de Evaluación de Carga son cubo + DMS).
#[derive(Debug, Deserialize)]
pub struct EvaluacionGuardada {
    #[serde(rename = "client_name")]
    pub cliente: String,
    #[serde(rename = "evaluations", default)]
    pub evaluaciones: Vec<EvaluacionDeDms>,
    /// Cómo ubicó el backend cada nombre de DMS del agente entre los DMS del cliente («Cuenta de clientes»).
    #[serde(rename = "dms_resolution", default)]
    pub ubicacion_de_dms: Vec<UbicacionDeDms>,
    /// DMS que el backend no pudo ubicar en ninguno: sus servidores quedaron juntos en la evaluación sin DMS.
    #[serde(rename = "dms_unresolved", default)]
    pub dms_sin_ubicar: Vec<String>,
    /// Criterios que el backend guardó como nota en su columna.
    #[serde(rename = "criteria_saved", default)]
    pub criterios_guardados: Vec<String>,
    /// Criterios sin columna de nota: su detalle sí se guarda, pero no suman a la general.
    #[serde(rename = "criteria_without_column", default)]
    pub criterios_sin_columna: Vec<String>,
    /// `false` si la tabla de detalle todavía no existe: las notas quedaron, el detalle no.
    #[serde(rename = "detail_stored", default)]
    pub detalle_guardado: bool,
}

/// A qué DMS del cliente ubicó el backend un nombre de DMS del agente y por qué camino: `exact` (igual a un DMS del cliente o del catálogo), `erp` (era el
/// nombre de un ERP del cliente), `client` o `similar` (parecido a un DMS del cliente o del catálogo) y `servers` (servidor por servidor con el catálogo de
/// tareas del cliente).
#[derive(Debug, Deserialize)]
pub struct UbicacionDeDms {
    #[serde(rename = "agent_name")]
    pub nombre_del_agente: String,
    pub dms: Option<String>,
    pub method: Option<String>,
}

/// La evaluación guardada de un DMS del cubo.
#[derive(Debug, Deserialize)]
pub struct EvaluacionDeDms {
    #[serde(rename = "identifier")]
    pub identificador: u64,
    /// `true` si se creó; `false` si ya existía (mismo día, cliente, cubo y DMS) y se actualizó.
    #[serde(rename = "created")]
    pub creada: bool,
    /// El DMS tal como lo mandó el agente; `None` en la evaluación sin DMS.
    #[serde(rename = "dms")]
    pub dms: Option<String>,
    pub scores: Calificaciones,
}

#[derive(Debug, Deserialize)]
pub struct Calificaciones {
    /// Evaluación general que calculó el backend (promedio de las notas guardadas).
    pub overall: Option<f64>,
}

/// Cómo se dice en consola el camino por el que el backend ubicó un DMS.
pub fn descripcion_del_metodo(metodo: Option<&str>) -> &'static str {
    match metodo {
        Some("erp") => "el nombre de un ERP del cliente",
        Some("client") => "parecido a un DMS del cliente",
        Some("similar") => "parecido a un DMS del catálogo",
        Some("servers") => "sus servidores, según el catálogo de tareas del cliente",
        _ => "coincidencia exacta",
    }
}

/// ¿Está activo el envío? Sí, salvo que `ENVIAR_EVALUACIONES` diga que no.
pub fn envio_activado() -> bool {
    envio_activado_segun(env::var(VARIABLE_DE_ENVIO).ok().as_deref())
}

fn envio_activado_segun(valor: Option<&str>) -> bool {
    !matches!(
        valor.map(|texto| texto.trim().to_lowercase()).as_deref(),
        Some("no" | "0" | "false" | "falso" | "off")
    )
}

impl SesionDelBackend {
    /// Envía el cubo evaluado de un cliente. `cuenta` es la cuenta del backend a la que el
    /// agente ya resolvió al cliente (la forma más precisa de que el backend lo encuentre).
    pub async fn enviar_evaluacion(
        &self,
        http: &Client,
        cliente: &str,
        cuenta: Option<&str>,
        cubo: &CuboDelArchivo,
    ) -> Result<EvaluacionGuardada, String> {
        let direccion = format!("{}{RUTA_DE_EVALUACIONES}", self.direccion);
        let cubo = cubo_para_enviar(cubo)?;
        let respuesta = http
            .post(&direccion)
            .header(ACCEPT, "application/json")
            .header(COOKIE, &self.cookie)
            .timeout(TIEMPO_MAXIMO_DEL_ENVIO)
            .json(&Solicitud { cliente, cuenta, cubo: &cubo })
            .send()
            .await
            .map_err(|error| format!("error de red al enviar la evaluación: {error}"))?;

        let estado = respuesta.status();
        if !estado.is_success() {
            let cuerpo = respuesta.text().await.unwrap_or_default();
            return Err(describir_el_rechazo(estado, &cuerpo));
        }
        respuesta
            .json::<EvaluacionGuardada>()
            .await
            .map_err(|error| format!("el backend guardó la evaluación pero respondió con formato inesperado: {error}"))
    }
}

/// Mensaje claro según el código con el que el backend rechazó la evaluación.
fn describir_el_rechazo(estado: StatusCode, cuerpo: &str) -> String {
    let detalle = recortar(cuerpo);
    match estado {
        StatusCode::UNAUTHORIZED => format!("el backend no aceptó la sesión ({estado}): {detalle}"),
        StatusCode::FORBIDDEN => format!(
            "el usuario del agente no tiene rol de administrador, así que el backend no deja insertar evaluaciones ({estado}): {detalle}"
        ),
        StatusCode::NOT_FOUND => format!("el backend no encontró al cliente entre sus cuentas ({estado}): {detalle}"),
        StatusCode::UNPROCESSABLE_ENTITY => format!("el backend rechazó la evaluación por inválida ({estado}): {detalle}"),
        _ => format!("el backend respondió {estado}: {detalle}"),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::salida::{CriterioDelArchivo, CuboDelArchivo, DmsDelArchivo};
    use serde_json::{Value, json};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn cubo_de_prueba() -> CuboDelArchivo {
        CuboDelArchivo {
            nombre: "Venta Autos".into(),
            dia_evaluado: "2026/12/09".into(),
            fecha_esperada: "2026/12/08".into(),
            tiempo_de_evaluacion: None,
            tiempo_ms: None,
            criterios: vec![CriterioDelArchivo {
                criterio: "Homologación".into(),
                calificacion: Some(8.0),
                motivo: "NA en 2 dimensiones.".into(),
                regla: "Cada dimensión debe tener 0 filas con NA.".into(),
                tiempo_ms: None,
                tiempo_de_evaluacion: None,
                dms: vec![DmsDelArchivo { dms: "BPRO".into(), calificacion: Some(8.0), servidores: vec![] }],
            }],
        }
    }

    #[test]
    fn la_solicitud_lleva_cliente_cuenta_y_cubo() {
        let cubo = cubo_de_prueba();
        let cuerpo = serde_json::to_value(Solicitud { cliente: "CONTINENTAL", cuenta: Some("Continental"), cubo: &cubo }).unwrap();
        assert_eq!(cuerpo["cliente"], "CONTINENTAL");
        assert_eq!(cuerpo["cuenta"], "Continental");
        assert_eq!(cuerpo["cubo"]["nombre"], "Venta Autos");
        assert_eq!(cuerpo["cubo"]["dia_evaluado"], "2026/12/09");
        assert_eq!(cuerpo["cubo"]["criterios"][0]["criterio"], "Homologación");
        assert_eq!(cuerpo["cubo"]["criterios"][0]["dms"][0]["dms"], "BPRO");
    }

    #[test]
    fn los_criterios_sin_nota_se_mandan_con_su_motivo() {
        let mut cubo = cubo_de_prueba();
        cubo.criterios.push(CriterioDelArchivo {
            criterio: "Prefijos en dimensiones claves".into(),
            calificacion: None,
            motivo: "Sin nota.".into(),
            regla: "x".into(),
            tiempo_ms: None,
            tiempo_de_evaluacion: None,
            dms: vec![],
        });
        let valor = cubo_para_enviar(&cubo).unwrap();
        let nombres: Vec<&str> = valor["criterios"].as_array().unwrap().iter().map(|c| c["criterio"].as_str().unwrap()).collect();
        assert_eq!(nombres, ["Homologación", "Prefijos en dimensiones claves"]);
        let sin_nota = &valor["criterios"][1];
        assert!(sin_nota["calificacion"].is_null());
        assert_eq!(sin_nota["motivo"], "Sin nota.");
    }

    #[test]
    fn sin_cuenta_resuelta_no_se_manda_el_campo() {
        let cubo = cubo_de_prueba();
        let cuerpo = serde_json::to_value(Solicitud { cliente: "ZIGA", cuenta: None, cubo: &cubo }).unwrap();
        assert!(cuerpo.get("cuenta").is_none());
    }

    #[test]
    fn el_envio_se_apaga_solo_con_no_cero_o_false() {
        assert!(envio_activado_segun(None));
        assert!(envio_activado_segun(Some("si")));
        assert!(envio_activado_segun(Some("")));
        for apagado in ["no", "NO", " 0 ", "false", "False", "off"] {
            assert!(!envio_activado_segun(Some(apagado)), "{apagado}");
        }
    }

    #[test]
    fn el_rechazo_explica_cada_caso() {
        assert!(describir_el_rechazo(StatusCode::FORBIDDEN, "x").contains("rol de administrador"));
        assert!(describir_el_rechazo(StatusCode::NOT_FOUND, "x").contains("no encontró al cliente"));
        assert!(describir_el_rechazo(StatusCode::UNPROCESSABLE_ENTITY, "x").contains("inválida"));
        assert!(describir_el_rechazo(StatusCode::UNAUTHORIZED, "x").contains("sesión"));
        assert!(describir_el_rechazo(StatusCode::BAD_GATEWAY, "x").contains("502"));
    }

    /// Servidor HTTP mínimo de un solo uso: devuelve la petición que recibió (cabeceras + cuerpo)
    /// por el canal y contesta con `estado` y `cuerpo`.
    fn servidor_de_un_solo_uso(estado: &str, cuerpo: Value) -> (String, std::sync::mpsc::Receiver<(String, Value)>) {
        let oyente = TcpListener::bind("127.0.0.1:0").unwrap();
        let direccion = format!("http://{}", oyente.local_addr().unwrap());
        let (emisor, receptor) = std::sync::mpsc::channel();
        let estado = estado.to_string();
        thread::spawn(move || {
            let (mut flujo, _) = oyente.accept().unwrap();
            let mut recibido = Vec::new();
            let mut bloque = [0u8; 8192];
            let (cabeceras, largo) = loop {
                let leidos = flujo.read(&mut bloque).unwrap();
                recibido.extend_from_slice(&bloque[..leidos]);
                if let Some(fin) = recibido.windows(4).position(|ventana| ventana == b"\r\n\r\n") {
                    let cabeceras = String::from_utf8_lossy(&recibido[..fin]).to_string();
                    let largo = cabeceras
                        .lines()
                        .find_map(|linea| linea.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                        .unwrap_or(0);
                    break (cabeceras, largo);
                }
            };
            let inicio_del_cuerpo = recibido.windows(4).position(|v| v == b"\r\n\r\n").unwrap() + 4;
            while recibido.len() < inicio_del_cuerpo + largo {
                let leidos = flujo.read(&mut bloque).unwrap();
                recibido.extend_from_slice(&bloque[..leidos]);
            }
            let cuerpo_recibido: Value = serde_json::from_slice(&recibido[inicio_del_cuerpo..inicio_del_cuerpo + largo]).unwrap();
            emisor.send((cabeceras, cuerpo_recibido)).unwrap();

            let texto = cuerpo.to_string();
            let respuesta = format!(
                "HTTP/1.1 {estado}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{texto}",
                texto.len()
            );
            flujo.write_all(respuesta.as_bytes()).unwrap();
        });
        (direccion, receptor)
    }

    fn sesion_en(direccion: String) -> SesionDelBackend {
        SesionDelBackend {
            direccion,
            cookie: "dca_sesion=token-de-prueba".into(),
            cuentas: vec![],
            erps: vec![],
            cubos_con_dms: Default::default(),
            cargas_de_noche: std::sync::Mutex::new(None),
        }
    }

    #[tokio::test]
    async fn envia_al_backend_con_la_cookie_y_lee_lo_que_guardo() {
        let respuesta = json!({
            "client_identifier": 1, "client_name": "Continental",
            "cube": "Venta Autos", "evaluation_date": "2026-12-09",
            "evaluations": [
                {"identifier": 7, "created": true, "dms": "BPRO", "dms_identifier": 1, "scores": {"overall": 8.0, "homologation": 8.0}},
                {"identifier": 8, "created": false, "dms": "INCADEA", "dms_identifier": 2, "scores": {"overall": 6.0, "homologation": 6.0}}
            ],
            "criteria_saved": ["Homologación"], "criteria_without_column": [],
            "dms_resolution": [
                {"agent_name": "BPRO", "dms": "BPRO", "method": "exact"},
                {"agent_name": "DCA TXT", "dms": "TXT", "method": "erp"},
                {"agent_name": "(sin DMS)", "dms": null, "method": null}
            ],
            "dms_unresolved": ["(sin DMS)"], "detail_stored": true
        });
        let (direccion, recibido) = servidor_de_un_solo_uso("201 Created", respuesta);

        let guardada = sesion_en(direccion)
            .enviar_evaluacion(&Client::new(), "CONTINENTAL", Some("Continental"), &cubo_de_prueba())
            .await
            .unwrap();

        let (cabeceras, cuerpo) = recibido.recv().unwrap();
        assert!(cabeceras.starts_with("POST /api/load-evaluations/agent HTTP/1.1"), "{cabeceras}");
        assert!(cabeceras.to_lowercase().contains("cookie: dca_sesion=token-de-prueba"), "{cabeceras}");
        assert_eq!(cuerpo["cliente"], "CONTINENTAL");
        assert_eq!(cuerpo["cuenta"], "Continental");
        assert_eq!(cuerpo["cubo"]["criterios"][0]["calificacion"], 8.0);

        assert_eq!(guardada.cliente, "Continental");
        assert_eq!(guardada.evaluaciones.len(), 2);
        let bpro = &guardada.evaluaciones[0];
        assert_eq!((bpro.identificador, bpro.creada, bpro.dms.as_deref()), (7, true, Some("BPRO")));
        assert_eq!(bpro.scores.overall, Some(8.0));
        let incadea = &guardada.evaluaciones[1];
        assert_eq!((incadea.identificador, incadea.creada, incadea.dms.as_deref()), (8, false, Some("INCADEA")));
        assert_eq!(guardada.dms_sin_ubicar, vec!["(sin DMS)".to_string()]);
        assert_eq!(guardada.ubicacion_de_dms.len(), 3);
        let por_erp = &guardada.ubicacion_de_dms[1];
        assert_eq!((por_erp.nombre_del_agente.as_str(), por_erp.dms.as_deref(), por_erp.method.as_deref()), ("DCA TXT", Some("TXT"), Some("erp")));
        assert_eq!(guardada.criterios_guardados, vec!["Homologación".to_string()]);
        assert!(guardada.detalle_guardado);
    }

    #[tokio::test]
    async fn un_cliente_sin_resolver_es_un_error_claro() {
        // El receptor se conserva vivo: si se suelta, el hilo del servidor falla al reportar lo recibido.
        let (direccion, _recibido) = servidor_de_un_solo_uso("404 Not Found", json!({"detail": "No se encontró un cliente que corresponda a «ZIGA»."}));

        let error = sesion_en(direccion)
            .enviar_evaluacion(&Client::new(), "ZIGA", None, &cubo_de_prueba())
            .await
            .unwrap_err();

        assert!(error.contains("no encontró al cliente"), "{error}");
        assert!(error.contains("ZIGA"), "{error}");
    }
}
