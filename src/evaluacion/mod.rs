//! Preparación de la estructura de evaluación por cubo.
//!
//! Cuando un cliente inicia sesión y se obtiene su catálogo de cubos, esos
//! cubos pasan a esta función. Si el cliente tiene el cubo «Venta Autos», se
//! crea la carpeta `evaluacion/venta autos/informacion actualizada/` y se deja
//! dentro la especificación de cómo se evalúa.
//!
//! El Criterio 1 (información actualizada) se calcula en el módulo
//! [`informacion_actualizada`], que lee las ejecuciones del backend.

pub mod informacion_actualizada;

pub use informacion_actualizada::{SesionDelBackend, evaluar_cliente};

use std::fs;
use std::path::Path;

use crate::clientes::InformacionCubo;

/// Nombre interno del cubo que dispara esta evaluación.
const CUBO_VENTA_AUTOS: &str = "VentaAutos";

/// Especificación de la evaluación del cubo «Venta Autos».
const ESPECIFICACION_VENTA_AUTOS: &str = r#"# Venta Autos: estructura de la evaluación

## 1. Criterio 1, información actualizada (backend, no Artus)

- Lee las ejecuciones del cubo «Venta Autos» en el backend desde `hoy − 3 días` hasta `hoy + 1`.
- Calcula el día hábil anterior y califica cada tarea: 10, 5 o 0.
- El resultado se agrupa como cliente → DMS (llave foránea `id_dms` de `ejecuciones`) → ERP (`erp_nombre`) → tarea → ejecuciones.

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

El criterio 1 es la excepción: mira solo una ventana corta de ejecuciones (3 días atrás más hoy).

Si corres el 1 de un mes, el mes actual tiene poca o ninguna información, así que los criterios pueden salir como «no hay unidades» o con 0. Hoy no hay forma de evaluar un mes anterior sin cambiar el filtro de `mes`.
"#;

/// Recibe los cubos obtenidos tras el inicio de sesión de un cliente. Si el
/// cliente tiene el cubo «Venta Autos», prepara la carpeta de evaluación y
/// escribe la especificación de cómo se evalúa.
pub fn preparar(cliente: &str, cubos: &[InformacionCubo]) -> Result<(), String> {
    if !cubos.iter().any(|cubo| cubo.nombre == CUBO_VENTA_AUTOS) {
        return Ok(());
    }

    let directorio = Path::new("evaluacion")
        .join("venta autos")
        .join("informacion actualizada");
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
