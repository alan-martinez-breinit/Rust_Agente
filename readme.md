# Rust Agente

Evaluador de tareas en Rust. Por ahora evalúa el criterio **«Información actualizada»** del cubo **Venta Autos** para cada cliente de Artus.

## Configuración

Copia `.env.example` a `.env` y completa los valores. El `.env` no se versiona.

- `BACKEND_URL`, `BACKEND_EMAIL`, `BACKEND_PASSWORD`: acceso al backend DCA, para saber el DMS de cada servidor y para **enviar las evaluaciones** (`POST /api/load-evaluations/agent`). El usuario debe ser administrador o superadministrador.
- `ENVIAR_EVALUACIONES=no` (opcional): no envía al backend, solo guarda el JSON. Por omisión envía.
- `CLIENTE_<ID>_API_URL`, `CLIENTE_<ID>_CLIENT_ID`, `CLIENTE_<ID>_CLIENT_SECRET`: un bloque por cliente de Artus.

## Ejecutar

Todos los clientes:

```powershell
cargo run
```

Solo algunos clientes:

```powershell
$env:SOLO_CLIENTES="CONTINENTAL"; cargo run
```

## Resultado

Cada cliente genera un archivo JSON en `evaluaciones/venta autos/informacion actualizada/<CLIENTE>.json`. Esa carpeta no se versiona.

La calificación es proporcional: cada servidor vale 10 si está al día y 0 si no. El DMS es el promedio de sus servidores y el cubo es el promedio de sus DMS.

Más detalle de los procesos en [documentation.md](documentation.md).
