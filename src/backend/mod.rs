//! Backend DCA. Sirve para el nombre del DMS de cada servidor y, en Inventario Autos, para saber si un servidor
//! está programado antes de medianoche («Cargas de noche», ver `cargas_de_noche`). La frescura sale de Artus.
//!
//! El DMS de una ejecución sale, en orden, de:
//! 1. `dms_nombre` del detalle de la ejecución;
//! 2. `erp_nombre` del detalle, buscado en el catálogo de ERP;
//! 3. el nombre de la tarea, buscando dentro de él un ERP del catálogo
//!    (p. ej. «Venta Autos - DCA Continental Allocation» → ERP «DCA Continental Allocation»).

pub mod cargas_de_noche;
pub mod envio_de_evaluaciones;
pub mod resolucion_de_cuenta;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use chrono::Days;
use reqwest::Client;
use reqwest::header::{ACCEPT, COOKIE};
use serde_json::Value;

use crate::auth::backend::{BackendCredenciales, cookie_de_sesion};
use crate::calendario::{formato_iso, hoy_en_mexico};

/// Cubos cuyas ejecuciones dan el DMS de cada servidor. Un servidor puede tener tareas en uno solo de ellos (p. ej.
/// CS Matriz solo aparece en Inventario Autos, San Rafael solo en Servicio y «Grupo ACASA», con su ERP TXT, solo en
/// los cubos de Objetivos y Lealtad), así que se buscan todos. Gana el primero que lo trae.
const CUBOS_PARA_EL_DMS: [&str; 9] = [
    "Venta Autos",
    "Inventario Autos",
    "Venta Servicio y Refacciones",
    "Objetivos Servicio",
    "Objetivos Autos",
    "Lealtad Predictivo",
    "CxC",
    "Finanzas",
    "Inventario Refacciones",
];
/// Días de historia en los que se buscan los servidores de la cuenta.
const DIAS_DE_HISTORIA: u64 = 120;
/// Para resolver solo unos cuantos servidores ambiguos basta con lo reciente: cada uno ejecuta a diario.
const DIAS_DE_HISTORIA_PARA_PENDIENTES: u64 = 10;
const TAMANO_DE_PAGINA: u32 = 500;
const MAXIMO_DE_PAGINAS: u32 = 20;
const TAMANO_DE_PAGINA_ERP: usize = 50;

/// Lo que el backend dice de un servidor de la cuenta: su DMS y el equipo (la máquina, p. ej. `BAICMETEPEC-SRV`) donde
/// corre su carga. En algunas cuentas el «servidor» de Artus es en realidad una compañía o agencia y el equipo es el
/// servidor de verdad.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ServidorDelBackend {
    pub dms: String,
    #[serde(default)]
    pub equipo: Option<String>,
}

/// Un ERP del catálogo (nombre normalizado) y el DMS al que pertenece.
#[derive(Debug, Clone)]
struct ErpDelCatalogo {
    normalizado: String,
    dms: String,
}

/// Sesión abierta contra el backend DCA.
pub struct SesionDelBackend {
    direccion: String,
    cookie: String,
    /// Cuentas que el backend conoce; se usan para resolver el identificador del cliente.
    pub cuentas: Vec<String>,
    erps: Vec<ErpDelCatalogo>,
    /// DMS de cada cubo por cuenta (`account_cube_dms` de las opciones del monitor): cuenta normalizada → cubo → DMS.
    cubos_con_dms: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    /// «Cargas de noche» de todas las cuentas: se piden una vez y se reutilizan con cada cliente.
    cargas_de_noche: Mutex<Option<Arc<Vec<cargas_de_noche::CargaDeNoche>>>>,
}

impl SesionDelBackend {
    /// Inicia sesión, lee las cuentas y el catálogo de ERP.
    pub async fn abrir(http: &Client) -> Result<Self, String> {
        let credenciales = BackendCredenciales::desde_el_entorno()?;
        let token = credenciales.iniciar_sesion(http).await?;
        let cookie = cookie_de_sesion(&token);
        let direccion = credenciales.direccion;

        let opciones = leer_json(http, &format!("{direccion}/api/etl/monitor/options"), &cookie).await?;
        let cuentas = opciones
            .get("accounts")
            .and_then(Value::as_array)
            .map(|lista| lista.iter().filter_map(|c| c.as_str().map(str::to_string)).collect())
            .unwrap_or_default();

        let erps = catalogo_de_erp(http, &direccion, &cookie).await?;
        let cubos_con_dms = cubos_con_dms_de(&opciones);

        Ok(Self {
            direccion,
            cookie,
            cuentas,
            erps,
            cubos_con_dms,
            cargas_de_noche: Mutex::new(None),
        })
    }

    /// «Cargas de noche» del backend (`/api/etl/monitor/night-loads`): a qué hora ejecuta cada servidor. Se lee una
    /// sola vez por sesión.
    pub async fn cargas_de_noche(&self, http: &Client) -> Result<Arc<Vec<cargas_de_noche::CargaDeNoche>>, String> {
        let guardadas = self.cargas_de_noche.lock().map_err(|_| "caché de cargas de noche inutilizable".to_string())?.clone();
        if let Some(cargas) = guardadas {
            return Ok(cargas);
        }
        let carga = leer_json(http, &format!("{}/api/etl/monitor/night-loads", self.direccion), &self.cookie).await?;
        let cargas = Arc::new(cargas_de_noche::cargas_desde_json(&carga));
        if let Ok(mut guardadas) = self.cargas_de_noche.lock() {
            *guardadas = Some(Arc::clone(&cargas));
        }
        Ok(cargas)
    }

    /// Servidor → su DMS, sin consultar el monitor: sale de «Cargas de noche» (los DMS con que ejecuta cada servidor, una
    /// sola lectura por corrida) y de los DMS de cada cubo (`account_cube_dms`, ya leído al abrir la sesión). De los DMS de
    /// un servidor se toma el del primer cubo de `CUBOS_PARA_EL_DMS` que tenga uno solo en común con él (el mismo orden del
    /// método lento). Devuelve también los servidores que quedaron ambiguos, para resolverlos por el monitor.
    pub async fn dms_rapido(
        &self,
        http: &Client,
        cuenta: &str,
    ) -> Result<(BTreeMap<String, ServidorDelBackend>, Vec<String>), String> {
        let cargas = self.cargas_de_noche(http).await?;
        let buscada = normalizar(cuenta);
        let por_cubo = self.cubos_con_dms.get(&buscada);
        // servidor → DMS con los que ejecuta
        let mut dms_de_cada: BTreeMap<String, std::collections::BTreeSet<String>> = BTreeMap::new();
        for carga in cargas.iter().filter(|c| normalizar(&c.cuenta) == buscada) {
            dms_de_cada.entry(carga.servidor.clone()).or_default().insert(carga.dms.clone());
        }
        let mut mapa = BTreeMap::new();
        let mut pendientes = Vec::new();
        for (servidor, propios) in dms_de_cada {
            let mut elegido: Option<String> = None;
            let mut ambiguo = false;
            for cubo in CUBOS_PARA_EL_DMS {
                let del_cubo = por_cubo.and_then(|cubos| cubos.get(cubo)).map(Vec::as_slice).unwrap_or(&[]);
                let comunes: Vec<&String> = propios.iter().filter(|dms| del_cubo.contains(dms)).collect();
                match comunes.len() {
                    0 => continue,
                    1 => elegido = Some(comunes[0].clone()),
                    _ => {
                        // Con varios DMS, el específico (BPRO, INCADEA, W32…) gana al genérico (TXT, «Sin DMS»): en los 306
                        // servidores de las cuentas coincide con lo que da el monitor.
                        let especificos: Vec<&&String> =
                            comunes.iter().filter(|dms| !matches!(dms.to_uppercase().as_str(), "TXT" | "SIN DMS")).collect();
                        if especificos.len() == 1 {
                            elegido = Some((*especificos[0]).clone());
                        } else {
                            ambiguo = true;
                        }
                    }
                }
                break;
            }
            match (elegido, ambiguo) {
                (Some(dms), _) => {
                    mapa.insert(servidor, ServidorDelBackend { dms, equipo: None });
                }
                _ => pendientes.push(servidor),
            }
        }
        Ok((mapa, pendientes))
    }

    /// Servidor → su DMS y su equipo, según las ejecuciones de la cuenta en cada cubo de `CUBOS_PARA_EL_DMS`.
    /// Un servidor sin DMS identificable no aparece en el mapa.
    ///
    /// Si `pendientes` trae nombres, solo se resuelven esos servidores y se deja de buscar en cuanto están todos: es la
    /// ruta lenta (una consulta al monitor por cubo y una por servidor) y solo corre para lo que la rápida no resolvió.
    pub async fn dms_de_los_servidores(
        &self,
        http: &Client,
        cuenta: &str,
        pendientes: &[String],
    ) -> Result<BTreeMap<String, ServidorDelBackend>, String> {
        let buscados: Vec<String> = pendientes.iter().map(|nombre| normalizar(nombre)).collect();
        let dias = if buscados.is_empty() { DIAS_DE_HISTORIA } else { DIAS_DE_HISTORIA_PARA_PENDIENTES };
        let mut mapa = BTreeMap::new();
        for cubo in CUBOS_PARA_EL_DMS {
            if !buscados.is_empty() && buscados.iter().all(|b| mapa.keys().any(|k: &String| normalizar(k) == *b)) {
                break;
            }
            for (servidor, (id_de_la_ejecucion, nombre_de_la_tarea)) in
                self.ejecuciones_por_servidor(http, cuenta, cubo, dias).await?
            {
                if mapa.contains_key(&servidor) {
                    continue;
                }
                if !buscados.is_empty() && !buscados.contains(&normalizar(&servidor)) {
                    continue;
                }
                let detalle = leer_json(
                    http,
                    &format!("{}/api/etl/monitor/execution/{id_de_la_ejecucion}", self.direccion),
                    &self.cookie,
                )
                .await
                .unwrap_or(Value::Null);
                let columnas = detalle.get("columns");

                let dms = texto_de(columnas, "dms_nombre")
                    .or_else(|| texto_de(columnas, "erp_nombre").and_then(|erp| self.dms_de_erp(&erp)))
                    .or_else(|| self.dms_de_texto(&nombre_de_la_tarea));

                if let Some(dms) = dms {
                    mapa.insert(servidor, ServidorDelBackend { dms, equipo: texto_de(columnas, "equipo") });
                }
            }
        }
        Ok(mapa)
    }

    /// DMS del ERP con ese nombre exacto (normalizado).
    fn dms_de_erp(&self, nombre: &str) -> Option<String> {
        let buscado = normalizar(nombre);
        self.erps
            .iter()
            .find(|erp| erp.normalizado == buscado)
            .map(|erp| erp.dms.clone())
    }

    /// DMS del ERP cuyo nombre aparece dentro del texto (gana el más largo).
    fn dms_de_texto(&self, texto: &str) -> Option<String> {
        let normalizado = normalizar(texto);
        self.erps
            .iter()
            .filter(|erp| erp.normalizado.len() >= 4 && normalizado.contains(erp.normalizado.as_str()))
            .max_by_key(|erp| erp.normalizado.len())
            .map(|erp| erp.dms.clone())
    }

    /// Servidor → (id de una ejecución, nombre de su tarea), leído del monitor de la cuenta.
    async fn ejecuciones_por_servidor(
        &self,
        http: &Client,
        cuenta: &str,
        cubo: &str,
        dias: u64,
    ) -> Result<BTreeMap<String, (String, String)>, String> {
        let hoy = hoy_en_mexico();
        let inicio = formato_iso(hoy - Days::new(dias));
        let fin = formato_iso(hoy);
        let direccion = format!("{}/api/etl/monitor", self.direccion);
        let tamano = TAMANO_DE_PAGINA.to_string();

        let mut ejecuciones: BTreeMap<String, (String, String)> = BTreeMap::new();
        let mut leidas = 0u64;
        let mut pagina = 1u32;

        loop {
            let numero = pagina.to_string();
            // El backend DCA no comparte el tope de peticiones de Artus: sin espera de turno.
            let t_respuesta = std::time::Instant::now();
            let respuesta = http
                .get(&direccion)
                .header(ACCEPT, "application/json")
                .header(COOKIE, &self.cookie)
                .query(&[
                    ("dateStart", inicio.as_str()),
                    ("dateEnd", fin.as_str()),
                    ("account", cuenta),
                    ("cubes", cubo),
                    ("pageSize", tamano.as_str()),
                    ("page", numero.as_str()),
                ])
                .send()
                .await
                .map_err(|error| format!("error de red al leer el monitor: {error}"))?;

            let estado = respuesta.status();
            if !estado.is_success() {
                let cuerpo = respuesta.text().await.unwrap_or_default();
                return Err(format!("el monitor respondió {estado}: {}", recortar(&cuerpo)));
            }
            let carga: Value = respuesta
                .json()
                .await
                .map_err(|error| format!("respuesta del monitor con formato inesperado: {error}"))?;
            crate::red::sumar_respuesta_del_backend(t_respuesta.elapsed());

            let tareas = carga
                .get("tasks")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            for tarea in &tareas {
                let servidor = tarea
                    .get("server")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|texto| !texto.is_empty());
                let id = tarea.get("execution_id").and_then(texto_de_un_valor);
                let nombre_de_la_tarea = tarea
                    .get("task_name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if let (Some(servidor), Some(id)) = (servidor, id) {
                    ejecuciones
                        .entry(servidor.to_string())
                        .or_insert((id, nombre_de_la_tarea));
                }
            }

            let total = carga.get("total").and_then(Value::as_u64).unwrap_or(0);
            leidas += tareas.len() as u64;
            if tareas.is_empty() || leidas >= total || pagina >= MAXIMO_DE_PAGINAS {
                break;
            }
            pagina += 1;
        }

        Ok(ejecuciones)
    }
}

/// Catálogo de ERP: cada ERP con el nombre de su DMS.
async fn catalogo_de_erp(http: &Client, direccion: &str, cookie: &str) -> Result<Vec<ErpDelCatalogo>, String> {
    let dms = leer_json(http, &format!("{direccion}/api/dms"), cookie).await?;
    let mut nombre_de_dms: BTreeMap<u64, String> = BTreeMap::new();
    for item in items_de(&dms) {
        if let (Some(id), Some(nombre)) = (
            item.get("identifier").and_then(Value::as_u64),
            item.get("name").and_then(Value::as_str),
        ) {
            nombre_de_dms.insert(id, nombre.trim().to_string());
        }
    }

    let mut erps = Vec::new();
    let mut desplazamiento = 0usize;
    loop {
        let carga = leer_json(
            http,
            &format!("{direccion}/api/erp?limit={TAMANO_DE_PAGINA_ERP}&offset={desplazamiento}"),
            cookie,
        )
        .await?;
        let items = items_de(&carga);
        let total = carga.get("total").and_then(Value::as_u64).unwrap_or(0) as usize;
        for item in &items {
            let nombre = item.get("name").and_then(Value::as_str).unwrap_or("").trim();
            let dms_del_erp = item
                .get("dms_identifier")
                .and_then(Value::as_u64)
                .and_then(|id| nombre_de_dms.get(&id));
            if let (Some(dms), false) = (dms_del_erp, nombre.is_empty()) {
                erps.push(ErpDelCatalogo {
                    normalizado: normalizar(nombre),
                    dms: dms.clone(),
                });
            }
        }
        desplazamiento += items.len();
        if items.is_empty() || desplazamiento >= total {
            break;
        }
    }
    Ok(erps)
}

/// `account_cube_dms` de las opciones del monitor: cuenta normalizada → cubo → DMS.
fn cubos_con_dms_de(opciones: &Value) -> BTreeMap<String, BTreeMap<String, Vec<String>>> {
    let mut resultado = BTreeMap::new();
    let Some(cuentas) = opciones.get("account_cube_dms").and_then(Value::as_object) else { return resultado };
    for (cuenta, cubos) in cuentas {
        let mut por_cubo = BTreeMap::new();
        for (cubo, dms) in cubos.as_object().into_iter().flatten() {
            let lista: Vec<String> = dms.as_array().into_iter().flatten().filter_map(|d| d.as_str().map(str::to_string)).collect();
            por_cubo.insert(cubo.clone(), lista);
        }
        resultado.insert(normalizar(cuenta), por_cubo);
    }
    resultado
}

/// GET con la cookie de sesión que devuelve JSON.
async fn leer_json(http: &Client, direccion: &str, cookie: &str) -> Result<Value, String> {
    let t_respuesta = std::time::Instant::now();
    let respuesta = http
        .get(direccion)
        .header(ACCEPT, "application/json")
        .header(COOKIE, cookie)
        .send()
        .await
        .map_err(|error| format!("error de red ({direccion}): {error}"))?;

    let estado = respuesta.status();
    if !estado.is_success() {
        let cuerpo = respuesta.text().await.unwrap_or_default();
        return Err(format!("el backend respondió {estado} ({direccion}): {}", recortar(&cuerpo)));
    }
    let carga = respuesta
        .json::<Value>()
        .await
        .map_err(|error| format!("respuesta con formato inesperado ({direccion}): {error}"));
    crate::red::sumar_respuesta_del_backend(t_respuesta.elapsed());
    carga
}

fn items_de(carga: &Value) -> Vec<Value> {
    carga
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn texto_de(columnas: Option<&Value>, nombre: &str) -> Option<String> {
    columnas
        .and_then(|columnas| columnas.get(nombre))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|texto| !texto.is_empty())
        .map(str::to_string)
}

fn texto_de_un_valor(valor: &Value) -> Option<String> {
    match valor {
        Value::String(texto) if !texto.trim().is_empty() => Some(texto.trim().to_string()),
        Value::Number(numero) => Some(numero.to_string()),
        _ => None,
    }
}

/// Mayúsculas, sin acentos ni signos: para comparar nombres.
pub fn normalizar(texto: &str) -> String {
    texto
        .chars()
        .filter_map(|caracter| match caracter {
            'a'..='z' | 'A'..='Z' | '0'..='9' => Some(caracter.to_ascii_uppercase()),
            'á' | 'Á' => Some('A'),
            'é' | 'É' => Some('E'),
            'í' | 'Í' => Some('I'),
            'ó' | 'Ó' => Some('O'),
            'ú' | 'Ú' | 'ü' | 'Ü' => Some('U'),
            'ñ' | 'Ñ' => Some('N'),
            _ => None,
        })
        .collect()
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
    fn el_id_de_la_ejecucion_se_lee_como_texto_o_numero() {
        assert_eq!(texto_de_un_valor(&Value::from("15634171")), Some("15634171".to_string()));
        assert_eq!(texto_de_un_valor(&Value::from(15634171)), Some("15634171".to_string()));
        assert_eq!(texto_de_un_valor(&Value::Null), None);
    }

    #[test]
    fn normaliza_quitando_acentos_y_signos() {
        assert_eq!(normalizar("DCA Continental-Allocation"), "DCACONTINENTALALLOCATION");
        assert_eq!(normalizar("Año"), "ANO");
    }

    #[test]
    fn el_dms_sale_del_nombre_de_la_tarea_con_el_erp() {
        let sesion = SesionDelBackend {
            direccion: String::new(),
            cookie: String::new(),
            cuentas: vec![],
            erps: vec![
                ErpDelCatalogo { normalizado: normalizar("DCA Continental Allocation"), dms: "TXT".into() },
                ErpDelCatalogo { normalizado: normalizar("DCA BMW"), dms: "INCADEA".into() },
            ],
            cubos_con_dms: BTreeMap::new(),
            cargas_de_noche: Mutex::new(None),
        };
        assert_eq!(
            sesion.dms_de_texto("Venta Autos - DCA Continental Allocation"),
            Some("TXT".to_string())
        );
        assert_eq!(sesion.dms_de_texto("Venta Autos - Servidor desconocido"), None);
    }
}
