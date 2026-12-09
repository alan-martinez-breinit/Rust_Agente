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
- **Descripción:** El resultado de cada cliente se escribe como `evaluaciones/venta autos/informacion actualizada/<CLIENTE>.json` (`src/salida.rs`). Además se envía al backend (ver el punto 5). La carpeta `evaluaciones/` queda fuera de git.

## 5. Envío de la evaluación al backend DCA

- **Fecha y hora:** 2026-12-09 17:30 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** Al terminar cada cliente, además de guardar el JSON, el agente lo manda al backend con `POST /api/load-evaluations/agent` (`src/backend/envio_de_evaluaciones.rs`). Esto reemplaza lo dicho en el punto 4 de que no se inserta nada.
  - **Sesión:** la misma que ya se abre para saber el DMS (`BACKEND_URL`, `BACKEND_EMAIL`, `BACKEND_PASSWORD`, cookie `dca_sesion`). La ruta exige un usuario **administrador o superadministrador**: con otro rol responde 403 y el agente lo dice.
  - **Cuerpo:** `{ "cliente": "<identificador del agente>", "cuenta": "<cuenta del backend>", "cubo": { … } }`. `cubo` es exactamente el que se guarda en el JSON (nombre, `dia_evaluado`, `fecha_esperada`, criterios con DMS y servidores). `cuenta` es la que resolvió `resolucion_de_cuenta.rs`; si no se resolvió, no se manda y el backend busca por `cliente`.
  - **Idempotente:** la llave en el backend es día evaluado + cliente + cubo. Correr el agente dos veces el mismo día **actualiza** la evaluación (`200`), no la duplica (`201` al crearla). Los criterios que llegan reemplazan a los suyos; los que no llegan se conservan.
  - **Lo que calcula el backend:** la evaluación general es el **promedio simple de las notas que recibió** (hoy 6 criterios implementados de 11 con columna, así que la general se mueve cuando se agreguen los demás). Los motivos van a `detalles_observaciones`; el detalle DMS → servidores va a la tabla `evaluaciones_carga_criterios` (si aún no existe, el backend guarda las notas y avisa).
  - **Si falla el envío** (red, 403, 404 cliente sin resolver, 422): se imprime el motivo y se sigue con el siguiente cliente; el JSON ya quedó guardado.
  - **Apagarlo:** `ENVIAR_EVALUACIONES=no` (también `0`, `false`, `off`) deja la evaluación solo en el archivo. Por omisión envía.
  - **Ojo:** `BACKEND_URL` de este `.env` apunta al backend desplegado; ahí insertará de verdad cuando tenga la ruta nueva.
- **Verificación:** 4 pruebas nuevas, entre ellas una que levanta un servidor HTTP local y comprueba ruta, cookie, cuerpo y lectura de la respuesta. Además se mandó el JSON real de CONTINENTAL a la API del backend en memoria: 201 al crear, 200 al reenviar sin duplicar, los 6 criterios a su columna (general 7.06).

## Pruebas

- `cargo test`: 19 pruebas unitarias sobre la rúbrica, las fechas, la búsqueda de cuenta y de DMS, y la lectura del catálogo.
- Corrida real con `SOLO_CLIENTES=CONTINENTAL`: resultado 5.94 / 10 (DMS BPRO 7.83, INCADEA 10.00, TXT 0.00).
