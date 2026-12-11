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
  - **Una evaluación por DMS:** el backend guarda una evaluación por cada DMS del cubo (la matriz de Evaluación de Carga tiene una columna por cubo + DMS), con la nota de cada criterio en ese DMS (la `calificacion` de su entrada). El backend **compara cada nombre de DMS con lo que el cliente tiene en «Cuenta de clientes»** (sus DMS, sus ERP y las empresas de su catálogo de tareas), así que el nombre puede venir distinto (p. ej. «DCA TXT» → TXT) o como «(sin DMS)»: en ese caso ubica cada servidor por el catálogo de tareas. El agente imprime una línea por DMS y, cuando un nombre no coincidió letra por letra, a cuál DMS lo ubicó y por qué camino; lo que no se pudo ubicar queda sin DMS y se avisa.
  - **Idempotente:** la llave en el backend es día evaluado + cliente + cubo + DMS. Correr el agente dos veces el mismo día **actualiza** cada evaluación (`200`), no la duplica (`201` si creó alguna). Los criterios que llegan reemplazan a los suyos; los que no llegan se conservan.
  - **Lo que calcula el backend:** la evaluación general de cada DMS es el **promedio simple de las notas que recibió** (la general se mueve cuando se agreguen criterios). Los motivos van a `detalles_observaciones`; el detalle por criterio (DMS → servidores) va a la columna `detalle_criterios` de `evaluaciones_carga` (sin tabla nueva) (si aún no existe, el backend guarda las notas y avisa).
  - **Si falla el envío** (red, 403, 404 cliente sin resolver, 422): se imprime el motivo y se sigue con el siguiente cliente; el JSON ya quedó guardado.
  - **Apagarlo:** `ENVIAR_EVALUACIONES=no` (también `0`, `false`, `off`) deja la evaluación solo en el archivo. Por omisión envía.
  - **Ojo:** `BACKEND_URL` de este `.env` apunta al backend desplegado; ahí insertará de verdad cuando tenga la ruta nueva.
- **Verificación:** 4 pruebas nuevas, entre ellas una que levanta un servidor HTTP local y comprueba ruta, cookie, cuerpo y lectura de la respuesta. Además se mandó el JSON real de CONTINENTAL a la API del backend en memoria: 201 al crear, 200 al reenviar sin duplicar, los 6 criterios a su columna (general 7.06).

## Pruebas

- `cargo test`: 19 pruebas unitarias sobre la rúbrica, las fechas, la búsqueda de cuenta y de DMS, y la lectura del catálogo.
- Corrida real con `SOLO_CLIENTES=CONTINENTAL`: resultado 5.94 / 10 (DMS BPRO 7.83, INCADEA 10.00, TXT 0.00).

## 6. Servidores sin registros cuentan como 0

- **Fecha y hora:** 2026-12-09 23:45 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** Los servidores del DMS que el agente conoce (ejecuciones de la cuenta de los últimos 120 días) y que un criterio no trajo —sin registros en el mes, o, en «Información actualizada», sin unidades en la ventana de revisión— se agregan a ese criterio **con calificación 0**. Así cuentan en la calificación de su DMS y del criterio, igual que en el total de la columna.
  - `salida::completar_servidores_sin_registros` agrega cada servidor con `calificacion: 0` y `sin_registros: true`; si el DMS no estaba en el criterio, lo agrega con todos sus servidores en 0.
  - Después recalcula cada DMS tocado (promedio de sus servidores, a dos decimales) y el criterio (promedio de sus DMS). El motivo del criterio nombra a los servidores agregados.
  - Un criterio de cubo, sin DMS (prefijos), no cambia. Si no hay sesión de backend (sin servidores por DMS), no se agrega nada.
- **Pruebas:** 5 nuevas en `salida.rs` (servidor en cero y recálculo, DMS completo en cero, criterio de cubo intacto, sin nada que agregar, informacion actualizada atrasada). `cargo test`: 90 pasan.

## 7. Prefijos de Clientes: clientes del mes por servidor, todo o nada

- **Fecha y hora:** 2026-12-09 19:10 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** El criterio «Prefijos en claves de Clientes» (6.1 de la rúbrica RUB-DCA-01) dejó de leer el catálogo completo de Clientes y ahora revisa la matriz servidor × Clientes del mes (`src/venta_autos/prefijos_claves/`).
  - **Qué se revisa:** por servidor, los clientes con unidades vendidas distintas de cero entre el día 1 del mes y hoy. Las filas de un mismo cliente se suman por servidor y clave. La clave es la que Artus muestra junto al nombre (`BDI-107273`, `*NA`).
  - **Calificación:** por servidor, todo o nada: **10** si todos sus clientes del mes tienen prefijo y **5** si al menos uno no lo tiene, sin importar cuántos fallen. El DMS es el promedio de sus servidores y el cubo el promedio de sus DMS. Los servidores del DMS sin clientes en el mes cuentan como 0 (punto 6).
  - **Nota por servidor:** el JSON trae `nota`, `clientes_evaluados` y `claves_sin_prefijo` en cada servidor. Ejemplo: «El servidor BYD Interlomas sacó 5 porque tiene un prefijo en *NA».
  - **Registros con NA:** un registro con prefijo válido cuyo cliente es NA (por ejemplo `S15-NA` en BMW Interlomas) **no entra en la evaluación**: ni sube ni baja la calificación, pero la nota del servidor y el motivo del criterio avisan que se encontró (`registros_na` en el JSON). La clave `*NA`, que no tiene prefijo, sí se evalúa y hace que el servidor saque 5.
  - **Qué es un prefijo válido (sin cambios):** alfanumérico junto al guion; antes del primer guion en general y después del guion en SUNROAD. Una clave sin guion (`*NA`, `29319`) no es válida.
  - Ya no se usa el caché de claves de Clientes (`cache/claves_*.json`).
  - **Motivo corto:** el motivo del criterio es un resumen sin nombres de clientes («N de M servidores sacaron 5 por tener clientes del mes sin prefijo»). Qué clientes fallan va en el detalle de cada servidor (`claves_sin_prefijo`, `registros_na`), que el backend y la modal del DMS leen.
- **Pruebas:** 17 en `prefijos_claves` (caso BYD Interlomas con `*NA`, caso BMW Interlomas con claves sin prefijo y `S15-NA`, varios clientes sin prefijo, clientes sin unidades, suma por servidor, SUNROAD, DMS y cubo). `cargo test`: 101 pasan. No se corrió contra Artus en vivo.

## 8. Servidores sin datos quedan sin nota (no cuentan como 0)

- **Fecha y hora:** 2026-12-10 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** Un servidor que no tiene datos para un criterio (sin registros en el mes, p. ej. «CS Automodena Metepec», o sin unidades en la ventana de «Información actualizada») ya **no cuenta como 0**: queda **sin nota** (`calificacion: null`, `sin_registros: true`). Así no baja el promedio de su DMS ni del criterio.
  - **DMS:** promedio solo de los servidores con nota. Si ninguno tiene nota, el DMS queda sin calificación (`null`).
  - **Criterio:** promedio de los DMS con nota; si ninguno tiene nota, el criterio conserva su valor.
  - **Motivo:** «Sin registros en el mes (sin nota, no cuentan): …».
  - **Backend y pantalla:** la explicación dice «sin nota, no cuenta en la calificación del DMS». En la lista de puntos por servidor se muestra «—» y se puede abrir el detalle.
- **Cambia respecto al punto 6:** el punto 6 (servidores en 0) queda reemplazado por este.
- **Pendiente de confirmar:** en «Información actualizada» un servidor sin unidades en la ventana de 31 días también queda sin nota (antes contaba como atrasado).
- **Pruebas:** 7 en `salida.rs` (sin nota, promedio solo de notas, DMS sin nota, criterio de cubo, sin cambios, información actualizada). `cargo test`: 112 pasan.

- **Clientes del mes (detalle):** cada servidor de «Prefijos» manda `claves_evaluadas`: todas las claves del mes que se evaluaron (con y sin prefijo), para que la modal del servidor las muestre en tabla y diga por qué salió esa calificación.

- **Regla de prefijos (última):** el prefijo de la clave decide. `*NA` (el cliente sin nombre, mal homologado) sí cuenta como cliente sin prefijo y baja el servidor a 5. Un nombre «NA» con clave que sí tiene prefijo (`GWT-NA`) pasa por su prefijo y se avisa como advertencia (nombre mal homologado), sin bajar la nota. Un nombre que no está en el catálogo se avisa y no se evalúa.
- **Claves por servidor:** cuando un mismo nombre de cliente tiene varias claves (p. ej. `HYI-…` de Hyundai Interlomas y `S10-HYS-…` de Hyundai Santa Fe), cada servidor solo cuenta las claves que vendieron en él. Antes se tomaba la primera clave del catálogo, sin mirar el servidor. Por eso el prefijo es correcto solo cuando la verificación por servidor se hace; cuesta unas 10 minutos por cliente la primera vez.
- **Prefijo de la clave:** lo que va antes del primer guion, alfanumérico y no vacío, sin importar si empieza con letra o número. Sin guion no cumple (`C019322`, `29319`, `*NA`). SUNROAD es la excepción: prefijo después del último guion.

## 9. Prefijos: unidades distintas de 0 sin sumar ni restar, y registros NA sin nota

- **Fecha:** 2026-12-11 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** Dos ajustes al criterio «Prefijos en claves de Clientes» (6.1 de la rúbrica). Reemplazan lo que dice el punto 7 en estos dos temas.
  - **Unidades distintas de 0, sin sumar ni restar:** un cliente es «del mes» si tiene **al menos un registro con unidades distintas de 0** (positivas o negativas). Ya no se suman las unidades por servidor y cliente: un cliente con +1 y −1 en el mes cuenta, aunque la suma sea 0. Cada cliente se cuenta una sola vez por servidor y clave. El mismo criterio se usa al verificar en qué servidores vendió cada clave (`servidores_que_vendieron`). El filtro vive en `claves::clientes_del_mes`; `FilaDeCliente` ya no lleva unidades.
  - **Registros tipo `S15-NA` sin nota:** un servidor que **solo** tiene registros con prefijo válido y cliente NA (`S15-NA`, `STT-NA`, …) queda **sin nota** (`calificacion: null`): no cuenta como 10 ni como 0, y no entra en el promedio de su DMS ni del criterio. Si tiene otros clientes, esos registros siguen sin entrar en la evaluación y el servidor se califica como siempre (10 o 5). La nota del servidor dice «queda sin nota: solo tiene registros con NA (…)».
  - **Cubo sin nada que calificar:** si ningún servidor tiene clientes del mes, o todos tienen solo registros NA, el criterio de prefijos queda **sin nota** (`calificacion: null` en el criterio) en lugar de 0. `CriterioDelArchivo.calificacion` pasó a `Option<f64>`; los demás criterios siguen mandando un número.
  - **DMS y cubo:** el DMS es el promedio de sus servidores con nota y el cubo el promedio de sus DMS con nota; sin ninguna nota quedan en `null`.
- **Ojo:** no se probó contra el backend real que acepte `calificacion: null` en el criterio (solo ocurre cuando ningún servidor tiene nada que calificar). Si lo rechazara, el JSON ya queda guardado y el agente imprime el motivo del envío fallido.
- **Pruebas:** 123 pasan (`cargo test`). Nuevas: servidor con solo `S15-NA` sin nota, registros similares (`STT-NA`, `123-NA`), servidor sin nota que no baja el DMS ni el cubo, DMS sin nota que no cuenta en el cubo, cubo sin clientes sin nota, y en `claves.rs` que +1 y −1 cuentan y que un registro en 0 no. No se corrió contra Artus en vivo.

## 10. Homologación, duplicados y nulos: reglas aclaradas y detalle por dimensión

- **Fecha:** 2026-12-11 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** Se ajustaron los criterios de homologación, información duplicada y nulos, no cuentan dos veces el mismo dato. El criterio de prefijos no se tocó.
  - **Homologación (solo «NA»):** un valor cuenta como NA si es el texto «NA» (o «N/A»). Un valor nulo, vacío, el texto «NULL» o `*NA` ya **no** es NA de homologación: eso es de nulos. Se agregó **VIN** a las dimensiones (7 en total: Compañía, Sucursal, Tipo de vehículo, Versión, Tipo de venta, Marca sucursal y VIN): un VIN «NA» es un error de homologación. Cada dimensión vale 10/7.
  - **Nulos (NULL, `*NA`, vacíos):** falla un valor nulo o vacío, el texto «NULL» y `*NA`. El texto «NA» sin asterisco ya no falla aquí (es de homologación). Antes `*NA` **no** se detectaba, por eso el cliente `*NA` pasaba sin penalizar. Nuevo/usado sigue aceptando solo «AUTOS NUEVOS» y «AUTOS USADOS».
  - **Duplicados:** sin cambios. Un VIN «NA» **sí** se agrupa (es NA en homologación y, si suma más de 1 unidad en la misma sucursal y compañía, también duplicado, como en el EAS de KIA Tlahuac). Solo las filas sin VIN no entran.
  - **Unidades distintas de 0:** homologación y nulos solo evalúan las filas con unidades vendidas distintas de 0 (positivas o negativas), como prefijos. No se suma ni se resta. Duplicados sigue sumando unidades por grupo (es lo que pide la regla).
  - **Detalle por dimensión:** cada servidor de homologación, nulos y duplicados trae `nota` con la dimensión donde está el problema y el valor encontrado, p. ej. «El servidor BYD Interlomas sacó 6.25 porque tiene nulos, *NA, vacíos o valores no permitidos en: Cliente (1 fila: «*NA»), Versión (2 filas: «null»).». Cada ítem agrega `valores_encontrados` (los primeros valores distintos). El motivo del criterio nombra las dimensiones por servidor: «BYD Interlomas (Cliente, Versión)». En duplicados la nota cita el VIN, la sucursal y la compañía.
- **Ojo:** al agregar VIN, la lectura de homologación es del tamaño de la de duplicados (una fila por VIN); Artus la corta en 5000 filas y el agente la reparte por servidor, así que hace más peticiones por cliente. No se corrió contra Artus en vivo.
- **Pendiente de confirmar:** al elegir las opciones se contestó «todas las filas» para homologación y nulos, pero el texto pedía unidades distintas de 0 «así como en prefijos»; se siguió el texto. Si debe evaluarse toda fila, se quita el filtro de `valores_de_filas_con_unidades` en `homologacion/datos.rs`.
- **Pruebas:** 137 pasan (`cargo test`). Nuevas: `*NA` y «null» en nulos, «NA» sin asterisco que no falla en nulos, valores nulos que no son NA de homologación, VIN «NA» en homologación y como duplicado, notas con la dimensión, y filas con unidades 0 que no se evalúan.

## 11. Información actualizada: el servidor atrasado vale 5

- **Fecha:** 2026-12-11 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** En el criterio «Información actualizada» (punto 01) el servidor que **no llega** al día hábil anterior vale **5** y ya no 0. El servidor al día sigue valiendo 10. Reemplaza lo que dice el punto 3.
  - **Servidor:** 10 si su último `dia` con unidades llega al día hábil anterior (o después); 5 si no. Un servidor con días en la ventana pero sin ningún día válido también vale 5.
  - **DMS y cubo:** igual que antes, promedio de los servidores con nota y promedio de los DMS. Ejemplo: un servidor al día (10) y uno atrasado (5) dan un DMS de 7.5.
  - **Sin cambios:** los servidores sin unidades en la ventana de 31 días siguen **sin nota** (no cuentan en el promedio) y, si ningún servidor tiene unidades, el cubo vale 0.
- **Pruebas:** 138 pasan (`cargo test`). Se actualizaron las de promedio de DMS y cubo y se agregó una que confirma 10 al día y 5 atrasado.

## 12. Homologación, nulos y duplicados: el servidor vale 10 o 5

- **Fecha:** 2026-12-11 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** Igual que prefijos, el servidor es todo o nada: **10** si todo lo evaluado cumple y **5** si algo falla, sin importar cuántas dimensiones o VIN fallen. Aplica a Homologación, Nulls o *NA e Información duplicada (antes era proporcional). El DMS y el cubo siguen siendo promedio. Reemplaza lo proporcional de los puntos 9 y 10.
- **Todos los criterios:** Formato de datos e Información negativa o positiva también pasaron a 10 o 5. Ahora los siete criterios califican al servidor igual: 10 si todo cumple, 5 si algo falla.
- **Pruebas:** 143 pasan.

## 13. Formato de datos: solo los campos FECHA

- **Fecha:** 2026-12-11 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** El criterio de formato de datos solo revisa los campos cuyo nombre contiene «FECHA». Cada uno debe traer una fecha AAAA-MM-DD o el valor por defecto 1900-01-01. Los demás campos ya no se revisan, así que nulos, vacíos y *NA en otros campos no bajan la calificación. El servidor vale 10 si todos sus campos de fecha cumplen y 5 si alguno falla.
- **Pruebas:** 144 pasan.
