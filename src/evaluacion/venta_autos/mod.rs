//! Evaluación del cubo «Venta Autos».
//!
//! Agrupa todo lo que se evalúa del cubo, hoy el Criterio 1
//! ([`informacion_actualizada`]). Al iniciar sesión un cliente y obtener su
//! catálogo, [`preparar`] crea la carpeta de salida y deja dentro la
//! especificación de cómo se evalúa el cubo.

pub mod informacion_actualizada;

pub use informacion_actualizada::{SesionDelBackend, evaluar_cliente, registrar_error_de_artus};

use std::fs;

use crate::clientes::InformacionCubo;
use informacion_actualizada::resultado::ruta_de_la_evaluacion;

/// Nombre interno del cubo que dispara esta evaluación.
const CUBO_VENTA_AUTOS: &str = "VentaAutos";

/// Especificación de la evaluación del cubo «Venta Autos».
const ESPECIFICACION_VENTA_AUTOS: &str = r#"# Venta Autos: estructura de la evaluación

## 1. Criterio 1, información actualizada (API de Artus del cliente)

- Fuente de frescura: `POST <CLIENTE>_API_URL/query.php` del propio cliente, no el backend DCA.
- Cubo `venta-autos`; dimensiones `servidor` (o `company`, según el repositorio) y `dia`; indicador `uds-vendidas` (unidades vendidas netas).
- La dimensión de servidor se resuelve con `GET /schema.php?cube=venta-autos`, porque su nombre cambia entre repositorios.
- Ventana consultada: desde el día hábil anterior menos 31 días hasta hoy más 1 día, con `period.key = 1` (día) y `pageSize = 1000`, paginando.
- Día hábil anterior: ayer, saltando el domingo (las cargas corren de lunes a sábado). Lunes → sábado.
- `date_key`: el valor de la dimensión `dia` (`AAAA/MM/DD`). Por cada servidor se toma su `date_key` más reciente.
- Regla todo o nada: si todos los servidores llegan al día hábil anterior, el criterio vale 10; si uno solo se queda atrás, vale 0.
- Confirmación: si la primera consulta deja el cubo en 0, se repite una vez y se unen los días de ambas lecturas, porque Artus puede responder con una réplica atrasada. El campo `lecturas_de_la_consulta` del JSON dice si bastó una (1) o hicieron falta dos (2).
- Fuente de estructura: el backend DCA (`/api/etl/monitor`) aporta la jerarquía DMS → servidor/ERP → tarea → ejecuciones. El veredicto de frescura de Artus se pega al servidor correspondiente.
- Salida: `evaluacion/venta autos/informacion actualizada/<CLIENTE>.json`.

## 2. Precarga desde Artus (un solo bloque para los criterios 2, 3, 4, 5 y 7)

Hace seis consultas agrupadas, una por grupo de dimensiones:

- `razon-social`, `sucursal`, `marca-sucursal`, `nuevo-usado`, `tipo-de-venta`, `marca`, `servidor`, `tipo-movimiento`, `estatus-cancelado`, `tipo-cancelacion`, `unidad-entregada`, `tipo-de-vehiculo`, `version`
- `vin`, `tipo-de-venta`, `sucursal`
- `clientes`
- `num-inventario`
- `folio-factura`
- `fec-factura`, `fecha-entrada-inventario`, `fecha-entrega`, `fecha-cancelacion`

Todas usan el indicador `uds-vendidas`.

Si un grupo llega al tope de 5000 filas, no se precarga y se consulta directo. Si eso también llega al tope, se parte por `fec-factura`.

## 3. Criterios que se calculan en memoria con la precarga

- **2, homologaciones:** cuatro ítems (compañía y marca, tipo de vehículo, versión y tipo de venta).
- **3, duplicados:** suma de unidades por VIN, sin Intercambio. Un VIN con más de 1 es duplicado.
- **4, negativa/positiva:** cancelaciones no mayores al 10 % de las unidades vendidas.
- **5, nulls o NA:** siete dimensiones.
- **7, formateo:** tres ítems (fechas en 1900-01-01, dimensiones demás en NA y campos obligatorios).

## Desde qué fecha se trae el periodo

No hay un rango histórico. Todas las consultas a Artus filtran por el mes calendario de hoy, con el formato `AAAA/MM` que devuelve `date.today()`. Es decir, cada corrida evalúa desde el día 1 del mes actual hasta la fecha de la corrida. Por ejemplo, una corrida del 7 de diciembre de 2026 usa el mes `2026/12`.

El criterio 1 es la excepción: mira una ventana de 32 días hacia atrás desde el día hábil anterior, para detectar también al servidor que dejó de cargar hace días.

Si corres el 1 de un mes, el mes actual tiene poca o ninguna información, así que los criterios pueden salir como «no hay unidades» o con 0. Hoy no hay forma de evaluar un mes anterior sin cambiar el filtro de `mes`.
"#;

/// Recibe los cubos obtenidos tras el inicio de sesión de un cliente. Si el
/// cliente tiene el cubo «Venta Autos», prepara la carpeta de evaluación y
/// escribe la especificación de cómo se evalúa.
pub fn preparar(cliente: &str, cubos: &[InformacionCubo]) -> Result<(), String> {
    if !cubos.iter().any(|cubo| cubo.nombre == CUBO_VENTA_AUTOS) {
        return Ok(());
    }

    // La ruta la define el guardado del criterio; aquí solo se reutiliza para no
    // mantener dos literales que puedan separarse.
    let directorio = ruta_de_la_evaluacion();
    fs::create_dir_all(&directorio).map_err(|error| {
        format!(
            "No se pudo crear '{}' para {cliente}: {error}",
            directorio.display()
        )
    })?;

    let ruta = directorio.join("instrucciones.md");
    let ya_existia = ruta.exists();
    fs::write(&ruta, ESPECIFICACION_VENTA_AUTOS)
        .map_err(|error| format!("No se pudo escribir '{}': {error}", ruta.display()))?;

    // Solo se informa la primera vez, para no repetir el aviso por cada cliente.
    if !ya_existia {
        println!("  Evaluación preparada: {}", ruta.display());
    }

    Ok(())
}
