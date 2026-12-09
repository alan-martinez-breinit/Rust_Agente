# Documentación de procesos

Cada proceso se registra con: fecha y hora, quién lo hizo (usuario de GitHub conectado), título y descripción.

---

## 1. Reestructuración del proyecto como evaluador de tareas

- **Fecha y hora:** 2026-12-09 11:28 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (usuario de GitHub conectado)
- **Descripción:** Se eliminó el código anterior del proyecto (módulos de clientes, evaluación y backend) y se dejó una estructura nueva. Se conservó `.env` y el historial de git. Se creó `Cargo.toml` con las dependencias necesarias (`chrono`, `dotenvy`, `reqwest` con native-tls, `serde`, `serde_json`, `tokio`) y se organizó el código por responsabilidad: `auth/`, `backend/`, `venta_autos/`, y módulos sueltos para Artus, calendario y salida.

## 2. Inicio de sesión y catálogo de cubos por cliente (Artus)

- **Fecha y hora:** 2026-12-09 11:28 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (usuario de GitHub conectado)
- **Descripción:** Cada cliente se toma de las variables `CLIENTE_<ID>_API_URL`, `CLIENTE_<ID>_CLIENT_ID` y `CLIENTE_<ID>_CLIENT_SECRET` del `.env`. Se inicia sesión con OAuth2 `client_credentials` (`src/auth/mod.rs`), se lee el catálogo de cubos (`codegen.php`) y se muestran sus cubos. Con `SOLO_CLIENTES` se limita la corrida a clientes concretos (por ejemplo, `CONTINENTAL`).

## 3. Evaluación del criterio «Información actualizada» del cubo Venta Autos

- **Fecha y hora:** 2026-12-09 11:28 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (usuario de GitHub conectado)
- **Descripción:**
  - Se consulta el cubo `venta-autos` por `POST query.php` con la dimensión de servidor (`servidor`, `company` o `servidores`), la dimensión `dia` y el indicador `uds-vendidas`. La ventana va desde el día hábil anterior menos 31 días hasta hoy más 1 día.
  - El día hábil anterior es ayer, saltando el domingo.
  - Calificación proporcional (`src/venta_autos/informacion_actualizada/mod.rs`):
    - Servidor: 10 si su último `dia` con unidades llega al día hábil anterior (o después), 0 si no.
    - DMS: promedio de sus servidores.
    - Cubo: promedio de sus DMS, redondeado a dos decimales.
  - El DMS de cada servidor se obtiene del backend DCA (`src/backend/mod.rs`). Solo se usa para eso: el nombre del DMS de cada servidor. Se busca en el detalle de la ejecución (`dms_nombre`, o `erp_nombre` cruzado con el catálogo de ERP) y, si no aparece, en el nombre de la tarea, buscando dentro de él un ERP del catálogo. Si no se identifica, el DMS queda como `(sin DMS)`.
  - La cuenta del backend se empareja con el identificador del cliente (`src/backend/resolucion_de_cuenta.rs`).

## 4. Salida en JSON por cliente

- **Fecha y hora:** 2026-12-09 11:28 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (usuario de GitHub conectado)
- **Descripción:** El resultado de cada cliente se escribe como `evaluaciones/venta autos/informacion actualizada/<CLIENTE>.json` (`src/salida.rs`). Por ahora la salida es solo local: no se inserta nada en el backend de `evaluaciones_carga`. La carpeta `evaluaciones/` queda fuera de git.

## Pruebas

- `cargo test`: 19 pruebas unitarias sobre la rúbrica, las fechas, la búsqueda de cuenta y de DMS, y la lectura del catálogo.
- Corrida real con `SOLO_CLIENTES=CONTINENTAL`: resultado 5.94 / 10 (DMS BPRO 7.83, INCADEA 10.00, TXT 0.00).
