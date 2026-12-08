//! Inicio de sesión y extracción de cubos de cada cliente (API de Artus).
//!
//! Recorre las credenciales `CLIENTE_<IDENTIFICADOR>_*` del archivo `.env`
//! (todas excepto las que empiezan con `BACKEND_`), inicia sesión mediante
//! OAuth2 `client_credentials`, descarga el catálogo de cubos, lo exporta a
//! `salida_clientes/<IDENTIFICADOR>.json` y evalúa el Criterio 1 del cubo
//! «Venta Autos» con la misma sesión de Artus del cliente.

mod artus;

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::Write;
use std::path::Path;

use reqwest::Client;
use serde::Serialize;

use artus::CredencialesCliente;

/// Cubos solicitados: (nombre interno en Artus, etiqueta legible, descripción corta).
/// Solo estos nueve se exportan por cliente, en este orden.
const CUBOS_REQUERIDOS: &[(&str, &str, &str)] = &[
    (
        "VentaAutos",
        "Venta Autos",
        "Ventas de autos nuevos y usados por sucursal, marca y periodo.",
    ),
    (
        "VentaServicioYRefacciones",
        "Venta Servicio y Refacciones",
        "Venta de servicio y refacciones (postventa) por sucursal y mes.",
    ),
    (
        "Cxc",
        "CxC",
        "Cuentas por cobrar (CxC): saldos y antigüedad por cliente y sucursal.",
    ),
    (
        "Finanzas",
        "Finanzas",
        "Estado financiero: Balance General y Estado de Resultados por mes.",
    ),
    (
        "ObjetivosAutos",
        "Objetivo Auto",
        "Objetivos de venta de autos por sucursal, vendedor y periodo.",
    ),
    (
        "ObjetivosServicio",
        "Objetivo Servicio",
        "Objetivos de servicio y refacciones (postventa) por sucursal y periodo.",
    ),
    (
        "InventarioAutos",
        "Inventario Autos",
        "Inventario de vehículos: piso, separados y disponibles por sucursal.",
    ),
    (
        "InventarioRefacciones",
        "Inventario Servicio",
        "Inventario de refacciones: existencias, pedidos y sobrestock.",
    ),
    (
        "LealtadPredictivo",
        "Lealtad Predictivo",
        "Clientes y VIN para campañas de lealtad y próximo servicio.",
    ),
];

/// Un cubo con su descripción corta.
#[derive(Serialize)]
pub struct InformacionCubo {
    /// Etiqueta legible del cubo (por ejemplo, "Venta Autos").
    pub cubo: String,
    /// Nombre interno del cubo en Artus (por ejemplo, "VentaAutos").
    pub nombre: String,
    pub clave: u64,
    /// Identificador corto del cubo (por ejemplo, "venta-autos").
    pub identificador: String,
    pub descripcion: String,
}

/// Resultado del inicio de sesión y del catálogo de un cliente (se escribe como JSON).
#[derive(Serialize)]
pub struct ResultadoCliente {
    pub cliente: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repositorio: Option<String>,
    pub direccion_api: String,
    pub total_cubos: usize,
    pub cubos: Vec<InformacionCubo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Recolecta las credenciales `CLIENTE_<IDENTIFICADOR>_{API_URL,CLIENT_ID,CLIENT_SECRET}`
/// del entorno. Ignora cualquier variable que empiece con `BACKEND_`.
pub fn credenciales_desde_el_entorno() -> Vec<CredencialesCliente> {
    let mut mapa: BTreeMap<String, CredencialesCliente> = BTreeMap::new();

    for (clave, valor) in env::vars() {
        if clave.starts_with("BACKEND_") {
            continue;
        }
        let Some(resto) = clave.strip_prefix("CLIENTE_") else {
            continue;
        };
        let valor = valor.trim().to_string();

        let (identificador, campo) = if let Some(nombre) = resto.strip_suffix("_API_URL") {
            (nombre, Campo::Direccion)
        } else if let Some(nombre) = resto.strip_suffix("_CLIENT_ID") {
            (nombre, Campo::IdentificadorCliente)
        } else if let Some(nombre) = resto.strip_suffix("_CLIENT_SECRET") {
            (nombre, Campo::SecretoCliente)
        } else {
            continue;
        };

        let entrada = mapa
            .entry(identificador.to_string())
            .or_insert_with(|| CredencialesCliente::nuevo(identificador));
        match campo {
            Campo::Direccion => entrada.direccion_api = valor,
            Campo::IdentificadorCliente => entrada.identificador_cliente = valor,
            Campo::SecretoCliente => entrada.secreto_cliente = valor,
        }
    }

    mapa.into_values()
        .filter(|credencial| {
            !credencial.direccion_api.is_empty()
                && !credencial.identificador_cliente.is_empty()
                && !credencial.secreto_cliente.is_empty()
        })
        .collect()
}

enum Campo {
    Direccion,
    IdentificadorCliente,
    SecretoCliente,
}

/// Inicia sesión en cada cliente, exporta sus cubos a `salida_clientes/` y,
/// con esa misma sesión, evalúa el Criterio 1 del cubo «Venta Autos».
pub async fn exportar_todos(
    cliente_http: &Client,
    sesion_del_backend: Option<&crate::evaluacion::SesionDelBackend>,
) -> Result<(), String> {
    let credenciales = credenciales_desde_el_entorno();
    if credenciales.is_empty() {
        return Err("No se encontraron credenciales CLIENTE_* en el entorno (.env).".to_string());
    }

    let directorio = Path::new("salida_clientes");
    fs::create_dir_all(directorio)
        .map_err(|error| format!("No se pudo crear '{}': {error}", directorio.display()))?;

    let total = credenciales.len();
    println!("Clientes a procesar: {total}\n");

    let mut exitosos = 0usize;
    let mut con_error = 0usize;

    for (indice, credencial) in credenciales.iter().enumerate() {
        print!(
            "[{}/{}] {:<16} ... ",
            indice + 1,
            total,
            credencial.identificador
        );
        let _ = std::io::stdout().flush();

        let (resultado, token_de_acceso) = procesar(credencial, cliente_http).await;
        match &resultado.error {
            None => {
                exitosos += 1;
                println!("Correcto ({} cubos)", resultado.total_cubos);
            }
            Some(error) => {
                con_error += 1;
                println!("ERROR: {error}");
            }
        }

        // Con los cubos ya obtenidos, prepara la evaluación del cubo «Venta Autos».
        if resultado.error.is_none() {
            if let Err(error) =
                crate::evaluacion::preparar(&credencial.identificador, &resultado.cubos)
            {
                eprintln!(
                    "  Aviso de evaluación ({}): {error}",
                    credencial.identificador
                );
            }
        }

        // Criterio 1: información actualizada. La frescura sale de Artus y la
        // estructura DMS/servidor/tarea/ejecuciones sale del backend.
        if let Some(token_de_acceso) = token_de_acceso.as_deref() {
            if let Err(error) = crate::evaluacion::evaluar_cliente(
                cliente_http,
                &credencial.direccion_api,
                token_de_acceso,
                &credencial.identificador,
                resultado.repositorio.as_deref(),
                sesion_del_backend,
            )
            .await
            {
                eprintln!(
                    "  Aviso de información actualizada ({}): {error}",
                    credencial.identificador
                );
            }
        } else if let Some(error_de_artus) = resultado.error.as_deref() {
            if let Err(error) = crate::evaluacion::registrar_error_de_artus(
                cliente_http,
                &credencial.identificador,
                &credencial.direccion_api,
                error_de_artus,
                sesion_del_backend,
            )
            .await
            {
                eprintln!(
                    "  Aviso de información actualizada ({}): {error}",
                    credencial.identificador
                );
            }
        }

        let ruta = directorio.join(format!("{}.json", credencial.identificador));
        let contenido = serde_json::to_string_pretty(&resultado).map_err(|error| {
            format!(
                "No se pudo serializar el JSON de {}: {error}",
                credencial.identificador
            )
        })?;
        fs::write(&ruta, contenido)
            .map_err(|error| format!("No se pudo escribir '{}': {error}", ruta.display()))?;
    }

    println!(
        "\nListo. Correctos: {exitosos} · con error: {con_error}.\nJSON por cliente en '{}/'.",
        directorio.display()
    );
    Ok(())
}

/// Procesa un cliente. Devuelve su resultado (para el JSON de cubos) y el token
/// de Artus, que reutiliza el Criterio 1 para no iniciar sesión dos veces.
async fn procesar(
    credencial: &CredencialesCliente,
    cliente_http: &Client,
) -> (ResultadoCliente, Option<String>) {
    match procesar_interno(credencial, cliente_http).await {
        Ok((repositorio, cubos, token_de_acceso)) => (
            ResultadoCliente {
                cliente: credencial.identificador.clone(),
                repositorio,
                direccion_api: credencial.direccion_api.clone(),
                total_cubos: cubos.len(),
                cubos,
                error: None,
            },
            Some(token_de_acceso),
        ),
        Err(error) => (
            ResultadoCliente {
                cliente: credencial.identificador.clone(),
                repositorio: None,
                direccion_api: credencial.direccion_api.clone(),
                total_cubos: 0,
                cubos: Vec::new(),
                error: Some(error),
            },
            None,
        ),
    }
}

async fn procesar_interno(
    credencial: &CredencialesCliente,
    cliente_http: &Client,
) -> Result<(Option<String>, Vec<InformacionCubo>, String), String> {
    let token_de_acceso = credencial.iniciar_sesion(cliente_http).await?;
    let catalogo = credencial.catalogo(cliente_http, &token_de_acceso).await?;

    let repositorio = artus::repositorio_de_catalogo(&catalogo);

    // Indexa el catálogo completo por nombre interno para quedarnos solo con los requeridos.
    let disponibles: BTreeMap<String, (u64, String)> = artus::extraer_cubos(&catalogo)
        .into_iter()
        .map(|(nombre, clave, identificador)| (nombre, (clave, identificador)))
        .collect();

    // Filtra en el orden solicitado; omite los cubos que el cliente no tenga.
    let cubos = CUBOS_REQUERIDOS
        .iter()
        .filter_map(|(nombre_interno, etiqueta, descripcion)| {
            disponibles
                .get(*nombre_interno)
                .map(|(clave, identificador)| InformacionCubo {
                    cubo: etiqueta.to_string(),
                    nombre: nombre_interno.to_string(),
                    clave: *clave,
                    identificador: identificador.clone(),
                    descripcion: descripcion.to_string(),
                })
        })
        .collect();

    Ok((repositorio, cubos, token_de_acceso))
}
