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
  - La cuenta del backend se empareja con el identificador del cliente (`src/backend/resolucion_de_cuenta.rs`). `PLASCENCIA_I` es la cuenta «Plasencia» y `PLASCENCIA_II` la cuenta «Plasencia II»: van en una tabla fija, porque por parecido no se distinguen. Si dos cuentas se parecen igual a un identificador, no se elige ninguna.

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

## 14. Cubos nuevos: carpetas con información actualizada y formato de datos

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** Se crearon en `src/` las carpetas de los cubos que faltaban: `inventario_autos/`, `postventa/`, `inventario_refacciones/`, `cxc/`, `finanzas/`, `lealtad_predictivo/`, `objetivo_autos/`, `objetivo_servicios/`, `venta_servicio/` y `venta_vs_inventario/`. Había carpetas vacías que ya existían (`objetivo_autos/`, `objetivo_servicios/`, `venta_servicio_refacciones/` y `lealtad_predicitivo/`) y se llenaron con los mismos criterios. Después se borraron `venta_servicio_refacciones/` y `lealtad_predicitivo/`, por ser el mismo cubo que `venta_servicio/` y que `lealtad_predictivo/`, y también `objetivos/`, creada por error con un nombre genérico. Cada una tiene su `mod.rs` y los dos criterios que se repiten en todos los cubos: `informacion_actualizada/mod.rs` y `formato_datos/` (`mod.rs` y `datos.rs`). Son copias de los criterios de «Venta Autos» con el nombre del cubo cambiado.
  - **Pendiente por cubo:** `formato_datos/datos.rs` todavía lee el indicador de unidades de Venta Autos (`crate::artus::INDICADOR_DE_UNIDADES`). Hay que cambiarlo por el indicador de cada cubo antes de usarlo; en cubos como CxC o Finanzas probablemente no exista.
  - **Sin conectar:** los módulos están declarados en `main.rs`, pero la evaluación todavía no los llama, así que el compilador marca su código como no usado.
- **Pruebas:** `cargo test` pasa 344 (144 anteriores y 200 de las copias de 10 cubos). No se corrió contra Artus.

## 15. Tiempo de evaluación en el JSON

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** El JSON de cada cliente trae el campo `tiempo_de_evaluacion`: los segundos y, entre paréntesis, la misma duración como 00:00:00 (ej. `312 s (00:05:12)`). Se mide desde que empieza la evaluación del cliente hasta justo antes de guardar el archivo. El envío al backend no entra en la medición, porque ocurre después de guardar. El cubo que se envía al backend no cambia.
- **Pruebas:** `cargo test` pasa 345. Nueva: el formato del tiempo (`salida::pruebas_de_tiempo`).

## 16. Dimensiones con otro nombre y criterios que no tumban al cliente

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** Al correr AUTOSUR, la consulta de duplicados falló con `UNKNOWN_DIMENSION` para «companias». Como el error abortaba al cliente, no se guardó su JSON. Se cambió lo siguiente:
  - La dimensión de compañías también se busca por el nombre que Artus muestra («Compañía»), si el cubo no tiene ni `companias` ni `compania` (`artus::slug_en_cubo`).
  - Un criterio que falla queda sin nota con el motivo del error (`sin_evaluar`). El resto de los criterios se evalúa y el JSON se guarda igual.
  - La consola imprime las dimensiones del cubo (`Dimensiones del cubo: slug (nombre), …`) para diagnosticar cubos distintos.
- **Pruebas:** `cargo test` pasa 346. Nueva: la resolución por nombre (`artus::pruebas`). No se corrió contra Artus; falta confirmar con AUTOSUR.

## 17. Información actualizada: todo o nada por criterio

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** Según la rúbrica (punto 1: «Datekey al día hábil anterior, sobre indicador de unidades vendidas netas. Por Servidor (Company)»), con un servidor que no llega al día hábil anterior está mal todo el criterio. Antes el servidor atrasado valía 5 y el criterio era un promedio. Ahora:
  - Servidor: 10 si su último día con unidades llega al día hábil anterior; 0 si no.
  - Criterio: 10 solo si todos sus servidores llegan; 0 si alguno no llega (`venta_autos/informacion_actualizada`).
  - `salida::completar_servidores_sin_registros` ya no vuelve a promediar este criterio, para que no pise el resultado todo o nada.
  - La regla que sale en el JSON y el motivo dicen lo mismo.
- **Confirmado:** un servidor sin unidades en los 31 días sigue sin nota y no cuenta como atrasado.
- **Pendiente:** las copias de este criterio en las carpetas de los otros cubos no se cambiaron.
- **Pruebas:** `cargo test` pasa 347. Se ajustaron las pruebas de información actualizada y una de `salida`.

## 18. Información actualizada: servidor sin información en la ventana

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** Un servidor del DMS sin información en la ventana de revisión (31 días) no se califica y no cuenta para el criterio. Ahora su nota dice su última fecha de información:
  - Se busca en el último año (366 días). Si tuvo información, la nota trae esa fecha (`Su última fecha de información es AAAA/MM/DD`); si no, dice que no hay información en el último año.
  - Su `ultimo_dia` queda en el JSON, `calificacion` queda `null` y `nota` explica el caso.
  - La consulta del último año solo se hace si hay servidores sin información en la ventana. Si falla, se avisa en consola y el criterio sigue sin esos servidores.
- **Pruebas:** `cargo test` pasa 349. Nuevas: servidor sin información con fecha y sin fecha en el último año.

## 19. Información actualizada: regla nueva en todas las carpetas de cubos

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** La versión de Información actualizada de Venta Autos (todo o nada, y servidor sin información con su última fecha) se copió a las carpetas `informacion_actualizada/mod.rs` de los demás cubos: `cxc`, `finanzas`, `inventario_autos`, `inventario_refacciones`, `lealtad_predictivo`, `objetivo_autos`, `objetivo_servicios`, `postventa`, `venta_servicio` y `venta_vs_inventario`. Solo cambia el nombre del cubo en el encabezado. Con esto se cierra el pendiente de las secciones 17 y 18.
- **Pruebas:** `cargo test` pasa 379. Las 30 nuevas son las de las diez copias.

## 20. Compañía por cliente (homologación y demás criterios que la leen)

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** La dimensión de compañía no se llama igual en todos los clientes: «compania», «companias» o «razon social» (slug `razon-social`). Según la tabla que me diste, la compañía de cada cliente quedó en `COMPANIA_POR_CLIENTE` (`src/artus.rs`). Al empezar a evaluar un cliente, `fijar_compania_del_cliente` guarda su slug; cuando un criterio pide `companias`, se usa ese slug si el cubo lo trae. Si no lo trae, se sigue con la búsqueda anterior (alternos y nombre «Compañía»).
  - Con esto AUTOSUR lee su compañía como `razon-social` en homologación, nulos, duplicados y negativa o positiva.
  - Los criterios de homologación y nulos siguen leyendo compañía, como pide la rúbrica (puntos 2.1 y 5.1).
- **Decidido:** VIN se queda en la lista de homologación aunque la rúbrica que me diste no lo mencione.
- **Pendiente:** la regla «Tipo de venta solo Flotilla o Menudeo» (punto 2.4) no está implementada. Y falta decidir si duplicados y negativa dejan de leer compañía.
- **Pruebas:** `cargo test` pasa 379. La prueba de la tabla está dentro de `artus::pruebas`.

## 21. Venta Servicio y Refacciones: información actualizada sobre Venta ($)

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** Se recreó la carpeta `venta_servicio_refacciones` (antes la había quitado como duplicada de `venta_servicio`). Ahora es un cubo aparte: «Venta Servicio y Refacciones» (`VentaServicioYRefacciones`, slug `venta-servicio-y-refacciones`, clave 30008 en Artus). Su información actualizada se mide con el indicador **Venta ($)** (slug `venta`, `$#,##0`), no con unidades.
  - Dimensiones confirmadas en el esquema de AUTOSUR: `dia` (Día), `servidor` (Servidor) y `razon-social` (Razon Social).
  - Regla: datekey al día hábil anterior, por servidor (Company), todo o nada. Un servidor sin información en la ventana no se califica y su nota dice su última fecha, igual que en Venta Autos.
  - `venta_servicio` no cambió.
- **Pendiente:** la lectura de Artus (`artus::dias_por_servidor`) pide `uds-vendidas` fijo para Venta Autos. Para este cubo tendrá que pedir `venta`, cuando se conecte. La carpeta solo tiene información actualizada; falta formato de datos.
- **Pruebas:** `cargo test` pasa 391. Las 12 nuevas son las del módulo de `venta_servicio_refacciones`.

## 22. Formato de datos en Venta Servicio y Refacciones; carpetas que faltan

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:**
  - `venta_servicio_refacciones` ahora tiene también `formato_datos` (`mod.rs` y `datos.rs`), copia del de Venta Autos. Solo cambia la lectura, que pide el indicador `venta` en vez de `uds-vendidas`.
  - Las carpetas `postventa` y `venta_servicio` ya no están en `src/` y no hay copia en el proyecto ni en Downloads. Para que el proyecto compile, se quitaron de `main.rs` sus declaraciones `mod`. Se borraron a propósito (lo confirmó el usuario), así que no se recrean.
- **Información actualizada de Venta Autos:** el código en disco ya aplica la regla todo o nada (un servidor sin llegar al día hábil anterior deja el criterio en 0). Se agregó una prueba de todo el recorrido (criterio, completar servidores sin registros y resultado) que lo confirma.
- **Pruebas:** `cargo test` pasa 357.

## 23. Base temporal del mes: una lectura de Artus y los criterios se evalúan desde ahí

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:**
  - Antes, cada criterio consultaba a Artus por su cuenta: homologación, nulos, duplicados, negativa o positiva y prefijos leían el mes cada uno.
  - Ahora, al empezar cada cliente, se hace una sola lectura del mes con las dimensiones que usan esos criterios: servidor, VIN, sucursal, tipo de vehículo, versión, tipo de venta, marca sucursal, clientes, nuevo/usado, tipo de movimiento y compañía (la que corresponde al cliente). Se guarda en memoria como base temporal de la corrida (`lectura::extraer_base` y `activar_base`).
  - `leer_completa` resuelve desde esa base: proyecta a las dimensiones que pide cada criterio y suma las unidades de cada grupo. Si la base no cubre el periodo o alguna dimensión, consulta a Artus como antes.
  - La base se borra al empezar cada cliente, para no usar datos de otro.
  - Sumar es válido porque Artus ya suma las unidades por combinación: sumar los grupos más finos da el mismo total que pedir el grupo grueso.
- **Lo que no cambia:** información actualizada (ventana de 31 días, por día), la consulta de última fecha de los servidores sin información y formato de datos (una lectura por campo FECHA). Siguen con sus propias lecturas.
- **Riesgos sin medir:** la lectura única tiene más dimensiones, así que puede cortarse más veces y pedir más páginas. Si pasa, puede costar más que las lecturas separadas. Y si la base queda incompleta, todos los criterios que la usan quedan marcados como incompletos. Hay que comparar el número de `Peticiones de lectura en este cliente` y el JSON contra una corrida anterior.
- **Pruebas:** `cargo test` pasa 358. Nueva: la proyección suma unidades por grupo y no resuelve lo que la base no trae.

## 24. Nulos: columnas corridas por la extracción en paralelo; negativa o positiva: base del porcentaje

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Nulos y homologación (AUTOSUR salía con 5 y Nuevo/usado en 952 filas):**
  - **Causa.** La extracción en paralelo de `main.rs` armaba la lista de dimensiones descartando las que no aparecían con ese nombre exacto en el esquema del cubo. En AUTOSUR la compañía se llama `razon-social` (no `companias`) y Nuevo/usado `nuevo-usado` (no `nuevousado`), así que se descartaban y cada columna siguiente se corría un lugar. Las reglas leen cada columna por su posición, así que evaluaban la dimensión equivocada: Nuevo/usado traía «DEMO», «FLOTILLA» (tipo de venta) o VINs (en AUTOPOLIS), y el contexto «Cliente» traía versiones. Homologación leía lo mismo, con las mismas columnas corridas.
  - **Arreglo.** Se piden siempre todas las dimensiones y en el orden de sus constantes. Un nombre distinto en el cubo ya lo resuelve `artus::slug_en_cubo`. Si el cubo no trae una dimensión con ningún nombre (`artus::dimensiones_que_faltan`), el criterio queda sin evaluar y el mensaje dice cuál falta, en vez de correr las columnas.
  - Los JSON de AUTOSUR y AUTOPOLIS anteriores a este arreglo tienen nulos y homologación mal evaluados.
- **Información negativa o positiva:**
  - **Fórmula (la del usuario, como en la tabla de Artus).** Porcentaje = |cancelaciones| ÷ Total × 100, donde Total es la suma de las unidades de todos los movimientos (unidades vendidas netas) y cancelaciones es la suma de las unidades de «CANCELACION». Ejemplo: Total 80 (FACTURACION 85, CANCELACION −5): −5 ÷ 80 = −0.0625 × 100 = −6.25 × −1 = 6.25 %, no llega al 10 %. Si el resultado es negativo se multiplica por −1; si es positivo, por 1.
  - **Error mío, corregido.** En una primera versión de este cambio dividí entre la facturación (sin restarle las cancelaciones) porque entendí mal «venta total de unidades netas». Se restauró el Total neto.
  - **Los 200 %.** Con esa fórmula, 3 facturadas y 2 canceladas dejan un Total de 1 y dan 200 % (Plasencia II, GAC Américas). También daban más de 100 % Continental (BYD Santa Fe, 233 %), Plasencia I (Kumi, 160 % y 144 %), Plasencia II (Ford Nayarit, 122 %) y Refrán (CH Reynosa, 109 %). No es un error de cálculo: la fórmula da eso.
  - **Tope de 100 %.** Como un porcentaje de cancelación no debe pasar de 100, se muestra 100 % y no cumple. Con Total ≤ 0 y cancelaciones también vale 100 % (p. ej. 1 facturada y 1 cancelada). La nota del servidor dice las unidades reales y lo que daba la fórmula: «Mingsan (2 canceladas de 1 netas = 100 %, la fórmula da 200 %: tope de 100 %)».
  - **JSON.** Cada servidor trae ahora su `nota` con las compañías que pasan del 10 % y sus unidades, p. ej. «04. Sureste Motriz SA de CV (4 canceladas de 22 netas = 18.18 %)». Cambió el texto de `regla` y de `motivo`. Los campos de cada compañía son los mismos de antes.
  - La calificación sigue igual: el servidor vale 10 si todas sus compañías cumplen y 5 si alguna no.
- **Pruebas:** nuevas: el ejemplo de la tabla (6.25 %), el tope de 100 % con la nota, Total en 0, sin cancelaciones, «Cancelacion» en minúsculas, la nota con las unidades, y que `dimensiones_que_faltan` reconoce `razon-social` y `nuevo-usado` como presentes.

## 25. Venta Servicio y Refacciones: información actualizada y homologación conectadas al agente

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:**
  - Después de evaluar Venta Autos, el agente evalúa el cubo `VentaServicioYRefacciones` (si el cliente lo tiene) en `main::evaluar_servicio_y_refacciones` y guarda `evaluaciones/venta servicio y refacciones/<CLIENTE>.json`. **No se manda al backend**: el envío de este cubo no está definido.
  - **Información actualizada:** sobre el indicador Venta ($) (`venta`), por servidor, todo o nada (10 si todos llegan al día hábil anterior, 0 si uno no). Usa la misma regla de lunes y fin de semana y la nota de última fecha para servidores sin información.
  - **Homologación** (`venta_servicio_refacciones/homologacion`): sin NA en Compañía, Sucursal, Marca sucursal, Clase Tipo Orden, Sub tipo venta y Tipo venta Serv/Most. Solo filas con Venta ($) distinta de 0; servidor 10 o 5; DMS y cubo promedian. Comparte los tipos de resultado con la homologación de Venta Autos. Si el cubo no trae alguna dimensión, queda sin evaluar y el mensaje la nombra.
  - Para leer Venta ($) se agregaron `artus::esquema_del_cubo`, `artus::dias_por_servidor_con_indicador` y `lectura::leer_completa_con_indicador`; las funciones de Venta Autos siguen igual.
- **Sin validar con datos reales:** solo pruebas (`cargo test` pasa 370). Falta correrlo con un cliente que tenga el cubo.

## 26. Venta Servicio y Refacciones: información duplicada

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** `venta_servicio_refacciones/informacion_duplicada`. Sobre el indicador Cantidad Ordenes Reparacion Facturadas (`cantidad-ordenes-reparacion-facturadas`), agrupado por compañía, sucursal, folio de orden (`folio-orden-reparacion`) y folio de factura (`folio-factura`); la suma de cada grupo no debe ser mayor a 1. Las filas sin folio de orden o de factura no se pueden agrupar y no se evalúan; un folio «NA» sí se agrupa. Servidor 10 si ningún grupo se repite, 5 si alguno sí; DMS y cubo promedian. La nota cita folios, sucursal y compañía de los grupos repetidos. El JSON trae `ordenes_duplicadas` por servidor. Va en el mismo archivo de Venta Servicio y Refacciones; si al cubo le falta una dimensión o el indicador, queda sin evaluar y lo dice.
- **Sin validar con datos reales:** solo pruebas.

## 27. Venta Servicio y Refacciones: nulls, NA o vacíos

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** `venta_servicio_refacciones/nulls_na_vacios`. Sobre Venta ($) del mes (filas con venta distinta de 0), por servidor: Compañía, Sucursal, Cliente, Tipo de vehículo, Tipo venta Serv/Most y Sub tipo venta no deben tener nulo, vacío, «NULL» ni `*NA`. Tipo venta Serv/Most solo permite SERVICIO, REFACCIONES, MOSTRADOR y HOJALATERIA; Sub tipo venta solo NA, MANO OBRA, TOT y REFACCION (comparación sin acentos ni mayúsculas). Servidor 10 o 5; DMS y cubo promedian. Reusa los tipos de Venta Autos.
- **Excepción de Sub tipo venta:** «NA» es válido solo en Venta Servicio y Refacciones. Por eso la homologación de este cubo no cuenta «NA» como error en Sub tipo venta (en Venta Autos no hay tal excepción).
- **Sin validar con datos reales:** solo pruebas.

## 28. Venta Servicio y Refacciones: formato de datos

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** se conectó `venta_servicio_refacciones/formato_datos`. Solo se revisan las dimensiones del cubo cuyo nombre en Artus contiene «FECHA»; cada una debe traer una fecha válida AAAA-MM-DD o el valor por defecto `1900-01-01`. Se leen por servidor sobre Venta ($) del mes. Servidor 10 si todos sus campos de fecha cumplen y 5 si alguno no; DMS y cubo promedian. Campos que llegan al tope de 5000 filas se marcan como lectura incompleta. Va en el mismo JSON de Venta Servicio y Refacciones.
- **Sin validar con datos reales:** solo pruebas.

## 29. Venta Servicio y Refacciones: prefijos en claves

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** `venta_servicio_refacciones/prefijos_claves`. Tres vistas del mes con Venta ($): (1) Clientes con Sub tipo venta MANO OBRA/REFACCION/TOT y Tipo venta Serv/Most SERVICIO; (2) Refacción con Sub tipo REFACCION y SERVICIO; (3) Refacción con Sub tipo REFACCION (sin filtrar tipo de venta). En todas, la clave debe traer prefijo antes del primer guion, igual que Venta Autos (una clave sin guion, como `406571` o `5/68565698AA`, está mal). Servidor 10 si las tres cumplen y 5 si alguna falla; **la nota y `claves_sin_prefijo` dicen en cuál vista falló y qué claves** (aunque otra vista esté bien). DMS y cubo promedian los servidores con nota.
- **Cómo se obtiene la clave:** las consultas de Artus devuelven el nombre, no la clave; se busca en el catálogo (`members.php`) como en Venta Autos, con caché de 24 h. Para eso `venta_autos::prefijos_claves::datos` se generalizó con `Vista` (cubo, dimensión, indicador, filtros) y `lectura` ganó `leer_completa_filtrada` y `leer_filtrada_con_indicador`.
- **Pendiente de medir:** el costo en peticiones de Refacción (muchos nombres, algunos con varias claves) no se ha probado con datos reales.

## 30. Cuellos de botella de tiempo (corrida de CONTINENTAL)

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Hallazgos:**
  - Cada consulta a Artus tarda ~0.5–1 s; la pausa de 150 ms por petición se suma. Venta Autos de CONTINENTAL tardó 13:29.
  - **Los 429 (demasiadas peticiones) congelaban todo:** al recibir un 429 se esperaba con `std::thread::sleep` (3, 6, 9… s), que bloquea el hilo y detiene a TODAS las lecturas que corren en paralelo en `tokio::join!`, y las demás seguían golpeando a Artus. Ahora `red::esperar_por_429` espera sin bloquear y detiene a todas las lecturas durante ese lapso.
  - **Venta Servicio y Refacciones corría sus criterios uno tras otro:** ahora corren a la vez (`tokio::join!`).
  - **Prefijos de Refacción es lo más caro del cubo de servicio:** CONTINENTAL tiene más de 5000 pares servidor–refacción en el mes, y la clave solo se obtiene buscando cada nombre en el catálogo (≈0.7 s por nombre). Ahora se buscan 4 a la vez y lo encontrado se guarda en caché 24 h (aunque una búsqueda falle), así que solo la primera corrida paga el costo completo.
- **Pendiente:** medir con una corrida real; las líneas «extracción … ms (req)» de la consola dicen cuánto tardó cada dataset de Venta Autos.

## 31. Extracción ancha en la BD temporal (Venta Autos y Venta Servicio y Refacciones)

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Idea:** se consulta Artus **una sola vez** por cliente y cubo, y todo se guarda en la BD temporal (SQLite); los criterios ya no consultan Artus: piden sus dimensiones y salen de ahí con `GROUP BY`.
- **Cómo:** `lectura::extraer_base` lee el mes con la unión de las dimensiones de todos los criterios (y de los indicadores: Venta ($) y Cantidad Ordenes Reparacion Facturadas en servicio), repartiendo por servidor y por día si Artus corta en 5000 filas. `lectura::activar_base` la guarda en la tabla `base` del archivo del almacén (`base_ancha.rs`). `leer_completa`, `leer_completa_con_indicador` y `leer_completa_filtrada` (con filtros fijos como un subtipo de venta, aplicados con `WHERE`) la usan primero; formato de datos también (`leer_de_la_base`). Se identifica por cubo, periodo, dimensiones e indicador: si algo no está, se consulta a Artus como antes.
- **Qué sigue en red:** DMS, información actualizada (ventana de 31 días), las claves de Clientes/Refacción (catálogo) y la verificación de claves por servidor.
- **Carpeta:** la BD temporal ahora se crea en `temp/` dentro del proyecto (ignorada por git) y se borra al terminar el cliente.
- **Si la extracción ancha falla o queda incompleta:** falla → cada criterio consulta a Artus (comportamiento anterior); incompleta → la consola lo avisa y los criterios marcan lectura incompleta.
- **Sin medir con datos reales.** La consola imprime «Extracción ancha: N filas × M dimensiones en X ms (R req)».

## 32. Venta Servicio y Refacciones se envía al backend

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** después de guardar el JSON, `evaluar_servicio_y_refacciones` llama a `enviar_al_backend` con el cubo «Venta Servicio y Refacciones» (`POST /api/load-evaluations/agent`, una evaluación por DMS). Respeta `ENVIAR_EVALUACIONES=no`. El backend (`ProyectoIADCA/backend`) acepta cualquier nombre de cubo y asigna cada criterio a su columna por nombre, así que no hizo falta cambiarlo; el criterio de prefijos se manda como «Prefijos en dimensiones claves», que el backend reconoce (con «Prefijos en claves» no lo habría ubicado y su nota se habría perdido). Los demás nombres ya coinciden: Información actualizada, Homologación, Nulls NA o vacíos, Formato de datos, Información duplicada.
- **Sin probar contra el backend real.**

## 33. Correcciones tras la primera corrida de ACASA con envío al backend

- **Fecha:** 2026-12-14 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **422 del backend:** el backend exige un número en la `calificacion` de cada criterio y rechazó toda la evaluación porque prefijos venía sin nota (`null`). Ahora `cubo_para_enviar` quita del envío los criterios sin nota (siguen en el JSON local).
- **Prefijos de servicio salía con 0 servidores:** los filtros de las vistas usaban «REFACCION», «MANO OBRA», «TOT», «SERVICIO», pero cada cliente escribe distinto el valor (en ACASA: «Refaccion», «Mano Obra», «Servicio»), así que el `WHERE` de la base ancha no encontraba nada. Ahora el filtro no distingue mayúsculas.
- **Pendiente:** si la base ancha falla y se vuelve a la lectura por red, el filtro por clave exacta puede dar `UNKNOWN_MEMBER` en clientes con otra escritura.
- **Dato a revisar de ACASA:** su Sub tipo venta trae valores de financiamiento (BANORTE, CONTADO…), así que nulos marcará esos valores como no permitidos.

## 34. Inventario Autos: información actualizada sobre Fecha Entrada Inventario

- **Fecha:** 2026-12-15 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** el criterio «Información actualizada» de Inventario Autos ahora usa la dimensión `fecha-entrada-inventario` por servidor (`Company`) con el indicador `uds-existencia`, en vez del `dia` copiado de Venta Autos. Solo cuentan las filas con existencia distinta de 0. Se aplica la misma regla todo-o-nada de Venta Autos: servidor con nota 10 si su última fecha de entrada llega al día hábil anterior (o después) y 5 si no; DMS promedio de servidores con nota; cubo 10 solo si todos llegan, 5 en caso contrario; servidores sin datos en la ventana de 31 días quedan sin nota con su última fecha. Se conserva el ajuste de fecha esperada por movimiento (regla de lunes/fin de semana) usando las fechas de entrada encontradas.
- **Implementación:** `artus::actividad_por_servidor_y_fecha` generaliza la consulta (dimensión de fecha + indicador + filtro de ceros); `artus::entradas_de_inventario_por_servidor` la usa con `fecha-entrada-inventario`/`uds-existencia`. `calendario::leer_fecha` acepta `AAAA-MM-DD` y `AAAA/MM/DD`. `salida::criterio_de_informacion_de_inventario` y `CARPETA_DE_INVENTARIO_AUTOS` (`evaluaciones/inventario autos/<CLIENTE>.json`). `main::evaluar_inventario_autos` valida esquema, extrae, evalúa, guarda y envía al backend; se llama en el bucle principal por cliente.
- **Pruebas:** `cargo test` pasa 404 (0 fallos, 1 ignorado); `cargo build --release` compila. Sin corrida real contra Artus en este cambio.
- **Pendiente de confirmar:** si «no siempre se actualiza» implica tolerar más de un día de atraso o excepciones por servidor; hoy se exige llegar al día hábil anterior y un servidor atrasado baja el cubo a 5.
- **Pendiente del cubo:** conectar el criterio 2 «Formato de datos»; su `formato_datos/datos.rs` todavía toma `INDICADOR_DE_UNIDADES` de Venta Autos, que no existe tal cual en Inventario Autos.

## 35. Venta Servicio y Refacciones con base temporal y lecturas en paralelo

- **Fecha:** 2026-12-15 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Motivo:** GOCAR tardó 385 s en Venta Autos y Venta Servicio iba más lento. Venta Autos leía el mes en serie, Servicio no tenía base temporal y cada criterio releía Artus por su cuenta (nulos, formato, duplicados y prefijos repetían el mes).
- **Descripción:**
  - **Servicio tiene base temporal** igual que Venta Autos (`AlmacenTemporal` + `lectura::extraer_base` + `activar_base`). Sus dimensiones están en `venta_servicio_refacciones::DIMENSIONES_DE_LA_BASE`: homologación y nulos, sin fechas, folios, clientes ni refacciones. Homologación sale de la base; nulos sale de la base en las seis dimensiones salvo Cliente; formato y prefijos leen de Artus por su cuenta; duplicados sigue con su lectura por servidor.
  - **La extracción ancha ya no tiene el tope de 12 peticiones.** Antes, con más de 10 servidores o con un servidor que pasara de 5000 filas, la base fallaba y cada criterio volvía a leer Artus. Ahora reparte por servidor y, si un servidor se corta, por día. Las consultas de cada reparto van en paralelo (hasta `lectura::SIMULTANEAS` = 6), y el orden de las filas se conserva.
  - **Venta Autos: sus fechas de formato ya no entran en la base.** Cada fecha multiplicaba las filas y hacía cortar la extracción. Formato lee cada fecha por su cuenta (una consulta chica por campo), que ya era así en paralelo (hasta 3).
  - **Nulos, formato, duplicados y prefijos corren en paralelo** (`buffered`, que conserva el orden). Las dos vistas de Refacción de prefijos siguen en serie porque comparten caché; la de Clientes va al mismo tiempo.
  - **Verificación de claves de prefijos** (`venta_autos/prefijos_claves/datos.rs`): una consulta por clave, que iba en serie, ahora va en paralelo. Esto también acelera Venta Autos.
- **Pruebas:** `cargo test` pasa 404 (0 fallos, 1 ignorado); `cargo build --release` compila sin errores nuevos.
- **Pendiente de medir:** la corrida real de GOCAR con `ENVIAR_EVALUACIONES=no`; comparar el tiempo de Venta Autos con los 385 s de antes y el de Servicio con el JSON nuevo.
- **Riesgo:** si un día de un servidor pasa de 5000 filas, esa parte queda incompleta y el criterio lo marca. Antes ese caso caía a la lectura por criterio.

## 36. Prefijos: verificación de claves en lotes y vistas de Refacción juntas

- **Fecha:** 2026-12-15 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Motivo:** en GOCAR, prefijos era casi todo el tiempo. Venta Autos hacía 428 peticiones (214 s) y Venta Servicio 1211 peticiones (~600 s). El cubo no trae `clave-cliente`, así que la clave de cada nombre se busca en el catálogo y, para los nombres con varias claves, hay que saber en qué servidores vendió cada una. Eso se hacía con una consulta por clave.
- **Descripción:**
  - **Lotes de verificación** (`claves.rs::lotes_de_verificacion`): cada consulta lleva como mucho una clave por nombre, porque la dimensión de Clientes sale con su nombre y no con su clave. Por ronda se toma la clave número r de cada nombre, y cada ronda se parte en lotes de 200 claves. Un lote que falla o queda incompleto se verifica clave por clave, como antes.
  - **Vistas de Refacción juntas** (`datos.rs::clientes_con_clave_de_vistas_con_tipo`): la vista «Refacción con SERVICIO» y la vista «Refacción» comparten dimensión y sub-tipo. Ahora se verifican en una sola serie de rondas: la consulta lleva la dimensión de tipo de venta, y de sus filas salen los servidores de las dos (la vista con SERVICIO suma solo sus tipos; la otra suma todos, igual que Artus al agrupar).
  - **Contadores**: se imprime, por vista, cuántos nombres están en caché, cuántas claves se verificaron, en cuántos lotes y cuántas peticiones costó. Es solo informativo.
- **Pruebas:** `cargo test` pasa 411 (0 fallos, 1 ignorado). Nuevas: lotes de una clave por nombre, atribución de filas a claves, sumas por tipo de venta.
- **Verificación con datos reales (GOCAR, backend arriba, `ENVIAR_EVALUACIONES=no`):**
  - Venta Autos: los 9 servidores con criterio de prefijos coinciden con la corrida por clave, claves y calificaciones incluidas.
  - Venta Servicio: los 9 servidores coinciden con la versión de lotes sin fusionar.
- **Resultados:**
  - Venta Autos: 385 s al inicio → **41 s**; peticiones 436 → 78.
  - Venta Servicio: 606 s → **238 s**; peticiones 1211 → 474; prefijos 405 s → 233 s.
- **Pendiente:** Venta Servicio con la versión por clave original no se corrió de punta a punta (solo la de lotes sin fusionar), así que la equivalencia de Servicio con la verificación por clave es por código, no por corrida. Las pruebas de Autos sí la confirman.
- **Pendiente de Servicio:** el piso de prefijos sigue siendo el nombre con más claves (cerca de 360 en refacciones), porque cada ronda lleva una clave por nombre.

## 37. Inventario Autos: «Información actualizada» por escalones sobre Fec_finOP

- **Fecha:** 2026-12-15 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Regla de negocio:** la Fecha Entrada Inventario debe estar actualizada, pero no siempre se actualiza. Por eso aquí no se usa el campo `dia` ni la Fecha Entrada Inventario: se mide la **Fec_finOP** (`fec-finop`) con Uds Existencia distinta de 0, por servidor (Company).
- **Escalones por servidor** (gana el primero que cumpla):
  1. **10**: tiene movimiento en el día hábil anterior (o después).
  2. **9**: en los últimos 7 días hábiles tuvo movimiento en **2 fechas distintas o más**. Los días hábiles son de lunes a sábado: el domingo no cuenta y la ventana se recorre (hoy 15: del 8 al 14, pero sin el domingo 13 son el 7 al 12 y el 14).
  3. **8**: tuvo movimiento durante el mes en curso (aunque sea solo el día 2).
  4. **7**: su último movimiento fue el mes anterior.
  5. **5**: su último movimiento fue hace 2 meses o más.
- **Promedio:** el DMS promedia a sus servidores y el cubo promedia a sus DMS. Un servidor sin movimientos en el último año no se califica y no cuenta en los promedios.
- **Notas:** cada servidor trae su `nota` con la razón de su calificación y qué sucursales llegan al día hábil anterior y cuáles no (con su último movimiento). El JSON también trae `sucursales` por servidor (`sucursal`, `ultimo_movimiento`, `al_dia`); el backend solo lee `ultimo_dia` y `al_dia`, así que ese detalle va en el JSON y en la nota.
- **Implementación:**
  - `inventario_autos/informacion_actualizada/mod.rs`: regla pura (`observar`, `servidores_sin_informacion`, `informacion_actualizada`) con sus pruebas.
  - `calendario::ultimos_dias_habiles`: la ventana de 7 días hábiles.
  - `main::evaluar_inventario_autos`: una sola lectura del último año por servidor, sucursal y Fec_finOP (en GOCAR son 29 filas y 1 petición). Se conserva la regla de lunes y fin de semana para la fecha esperada.
  - Se quitó la lectura vieja de Fecha Entrada Inventario (`artus::entradas_de_inventario_por_servidor`).
- **Variable `CUBOS`:** elige qué cubos corren. Sin ella, `cargo run` evalúa solo Venta Autos y Venta Servicio y Refacciones. `CUBOS=inventario-autos`, `CUBOS=venta-autos,inventario-autos` o `CUBOS=todos`.
- **Pruebas:** `cargo test` pasa 415 (0 fallos, 1 ignorado).
- **Corrida real (GOCAR, `ENVIAR_EVALUACIONES=no`):** 9.72. Diez servidores con 10; MG METEPEC y MG TOLLOCAN (último movimiento 2026/08/31) con 5; MG Metepec sin movimientos en el último año. GDS LeonMotors sale con 10 y su nota dice que la sucursal VW Comerciales se quedó en 2026/11/30.
- **Interpretación a confirmar:** el 9 pide movimiento en 2 fechas distintas dentro de los últimos 7 días hábiles. Si bastara una, es `FECHAS_MINIMAS_EN_LA_VENTANA` en el módulo.
- **Pendiente:** el criterio 2 «Formato de datos» de Inventario Autos sigue sin conectarse.

## 38. Inventario Autos: «Información actualizada» con dos rutas (FechaFinOP y FechaEntradaInv)

- **Fecha:** 2026-12-16 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Qué reemplaza:** los escalones sobre Fec_finOP del §37. Esa regla ahora es solo la ruta B (con otra fecha); la ruta A es nueva. Se evalúa por servidor/company en las dos rutas; la sucursal solo alimenta las notas.
- **Ruta por servidor:** cada servidor usa la ruta de su DMS. SIA, QUITER e INTEGRAL van por la **ruta B** (Fecha Entrada Inventario) aunque el cubo traiga FechaFinOP. Los demás van por la **ruta A** si el cubo trae `fec-finop`, y si no por la **ruta B**. El cubo se lee una vez por cada campo de fecha que haga falta (`fec-finop` con sucursal para las notas; `fecha-entrada-inventario` sin sucursal). `RUTA_INVENTARIO=entrada` (o `fin-op`) fuerza una ruta para todos los servidores, para probarla. Corrida de GOCAR (sin enviar): 8.22; MG Quiter (QUITER) sale por la ruta B con 9.
- **Ruta A (FechaFinOP), con existencia distinta de 0.** No se agrupa ni se toma una fecha máxima: se mira si el servidor tiene como FechaFinOP la fecha de hoy o la del día hábil anterior. Las fechas posteriores a hoy (cierres de mes) no cuentan.
  1. Tiene la fecha de hoy: **10**.
  2. Si no, tiene la del día hábil anterior (o una fecha entre él y hoy): **10** si el servidor está programado antes de medianoche y **5** si no, o si el backend no tiene dato de su programación.
  3. Si no tiene ninguna de las dos (más de 1 día de antigüedad): **5**.
- **Ruta B (Fecha Entrada Inventario), con existencia distinta de 0.** Se agrupa por servidor y se toma su **fecha máxima**: **10** si es el día hábil anterior (o después); **9** si cae en los últimos 7 días hábiles (lunes a sábado; basta esa fecha); **8** si es del mes en curso; **7** si fue el mes anterior; **5** en cualquier otro caso. Esta ruta lee por servidor y fecha, sin sucursal.
- **Programación antes de medianoche:** sale de «Cargas de noche» del backend, `GET /api/etl/monitor/night-loads` (la misma pantalla del frontend). Cada fila trae cuenta, DMS, servidor, `before_midnight`, horas y ejecuciones; «antes de medianoche» son las ejecuciones que empiezan de las 20:00 a las 23:59. Un servidor puede salir en los dos tramos: cuenta **el tramo con más ejecuciones** (en un empate, después de medianoche). Se lee una vez por sesión (`SesionDelBackend::cargas_de_noche`) y se empareja por cuenta y por nombre de servidor sin mayúsculas, acentos ni signos. Sin sesión, cuenta o respuesta del backend, el servidor con FechaFinOP del día hábil anterior vale 5 y la nota lo dice.
- **Promedio y notas:** igual que antes. El DMS promedia a sus servidores y el cubo a sus DMS; un servidor sin movimientos en el último año no se califica. La nota dice por qué salió la calificación; en la ruta A también qué sucursales tienen la FechaFinOP de hoy o del día hábil anterior.
- **JSON:** el servidor lleva `ultimo_dia` (ruta A: la FechaFinOP que contó; vacío si es atrasado, porque ahí no hay fecha máxima), `al_dia`, `filas_evaluadas` (existencia de esa fecha) y `sucursales`. La `regla` del criterio cambia según la ruta.
- **Implementación:** `backend/cargas_de_noche.rs` (lectura y decisión del tramo, pura), `inventario_autos/informacion_actualizada/mod.rs` (`informacion_actualizada_fin_op`, `informacion_actualizada_entrada_inv`, `elegir_ruta`), `salida::criterio_de_informacion_de_inventario`, `main::evaluar_inventario_autos` y `programacion_de_medianoche`.
- **Pruebas:** `cargo test` pasa 429 (0 fallos, 1 ignorado).
- **Corrida real (GOCAR, `ENVIAR_EVALUACIONES=no`, backend arriba):** ruta A: 8.47; 9 servidores con FechaFinOP de hoy (10), EuroFrance con la del día hábil anterior pero programado después de medianoche (5; 6 ejecuciones antes y 1066 después), MG METEPEC y MG TOLLOCAN sin FechaFinOP de hoy ni del día hábil anterior (5), y MG Metepec sin movimientos en el último año. Ruta B forzada sobre el mismo cubo: 9.17.
- **Decisiones que tomé sin que se confirmaran:** el empate de tramos cuenta como después de medianoche; el servidor sin dato de programación vale 5; una fecha entre el día hábil anterior y hoy (p. ej. el domingo de un lunes) cuenta como día hábil anterior.
- **Pendiente:** el criterio «Formato de datos» y los demás de Inventario Autos siguen sin conectarse. La ruta B no se ha corrido con un cubo que de verdad no traiga FechaFinOP (ninguno lo hace hoy).

## 39. Inventario Autos: «Nulls, NA o vacíos» revisa las dimensiones de todos los criterios

- **Fecha:** 2026-12-17 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Motivo:** EuroFrance (DMS TXT) salió con 5 en Formato de datos porque «Fecha Demo» traía `*NA`, pero Nulls salió con 10: ese campo no estaba entre las dimensiones de Nulls. Un `*NA` en cualquier campo que usa un criterio debe bajar también a Nulls.
- **Qué revisa ahora Nulls (todo o nada por servidor: 10 si todo cumple, 5 si algo falla):**
  1. Sus seis dimensiones de antes, leídas juntas: Compañía, Sucursal, Tipo de vehículo, Versión, Nuevo/usado y Marca sucursal (cinco de ellas son las de Homologación).
  2. **Cada campo de fecha de Formato de datos** (nombre con «FECHA»), para todos los servidores, como ese criterio.
  3. **La fecha de Información actualizada** (`fec-finop` o `fecha-entrada-inventario`) solo en los servidores que la usan según su ruta, y solo si Formato de datos no la revisa ya.
  4. **El VIN**, que usa Información duplicada.
  5. **Siempre, en todos los servidores:** Fecha Demo, Fecha Entrada Inventario, VIN y Número Inventario. Se buscan en el cubo por slug o por nombre sin acentos ni signos (el slug de Número Inventario no se verificó contra Artus); si el cubo no trae alguno, la corrida lo avisa y no lo revisa. Fecha Entrada Inventario, al ir aquí, se revisa en todos los servidores y no solo en los de la ruta B.
  Falla un valor nulo, vacío, «(vacío)», «NULL» o `*NA`. El «NA» sin asterisco sigue siendo de Homologación.
- **Lectura:** los puntos 2 a 4 se leen de uno en uno (servidor + campo, indicador de existencia, `nulos::leer_campo`) y cada uno cuenta como una dimensión más del servidor (`nulos::CampoAdicional`). Solo cuentan los grupos con existencia distinta de 0, igual que las demás dimensiones de Nulls. Un campo que no se puede leer no tumba el criterio: se avisa y la lectura queda marcada como incompleta.
- **JSON:** cada campo nuevo es un ítem más del servidor (`items`, con `dimension` = nombre del campo), así que el backend y el modal «Por qué salió» lo muestran sin cambios. La `regla` y el `motivo` dicen cuántas dimensiones se revisaron.
- **Implementación:** `inventario_autos/nulos/mod.rs` (`nulos`, `leer_campo`, `CampoAdicional`) y `main::criterio_de_nulos_de_inventario`.
- **Límite a tener en cuenta:** Formato de datos lee todas las filas del periodo; Nulls solo las de existencia distinta de 0. Un `*NA` en un grupo con existencia 0 baja Formato de datos pero no Nulls.
- **Pruebas:** nuevas en `nulos`: `*NA` en un campo de fecha baja al servidor aunque las seis dimensiones estén bien, fecha válida deja 10, VIN nulo baja, y el campo de otro servidor no afecta. **No se compiló ni se ejecutó** (no se corrió `cargo test` ni el evaluador).
- **No cambia:** Venta Autos y Venta Servicio y Refacciones (sus Nulls siguen con sus dimensiones de antes).

## 40. Inventario Refacciones: homologación (Compañía y Sucursal llenas)

- **Fecha:** 2026-12-17 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Qué hay:** primer criterio conectado del cubo «Inventario Refacciones» (slug `inventario-refacciones`). El cubo ya tenía los módulos de información actualizada y formato de datos, pero no estaban en la corrida; ahora hay una evaluación propia (`main::evaluar_inventario_refacciones`) que por ahora solo trae Homologación. Se activa con `CUBOS=inventario-refacciones` (o `todos`) y escribe `evaluaciones/inventario refacciones/<CLIENTE>.json`.
- **Regla:** por servidor, en las filas con existencia distinta de 0, **Compañía** y **Sucursal** deben estar llenas con sus subatributos: vacío, nulo, «(vacío)», «NULL» y «NA» no cumplen. Todo o nada: 10 si las dos cumplen, 5 si alguna falla; el DMS y el cubo promedian. Es la regla «Llena» de Inventario Autos.
- **Lo que se verificó contra Artus (esquema de Plasencia II, solo lectura):** el cubo trae `servidor`, `compania` (la compañía se resuelve por cliente con `artus::slug_en_cubo`), `sucursal` y `marca-sucursal`, y su indicador de existencia se llama **`existencia`** (no `uds-existencia`; constante `INDICADOR_DE_EXISTENCIA_DE_REFACCIONES`). `existencia` es un saldo (agrega por el último valor del periodo).
- **Implementación:** `inventario_refacciones/homologacion/mod.rs`; `inventario_autos::homologacion` se generalizó (`homologacion_de` y `filas_con_indicador`) y Inventario Autos sigue igual.
- **Decisiones sin confirmar:** «subatributos» se tomó igual que en Inventario Autos (sin dimensiones extra); las filas se agrupan por servidor, compañía y sucursal (el cubo no se lee por refacción). El JSON se manda al backend con el nombre «Inventario Refacciones» si el envío está activo; no se verificó que el backend lo acepte.
- **Pruebas:** nuevas en el módulo (diez, vacío/NA/NULL, sin filas). **No se compiló ni se ejecutó.**

## 41. Inventario Refacciones: nulos y formato de datos

- **Fecha:** 2026-12-17 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Nulls, NA o vacíos:** por servidor, en los grupos con existencia distinta de 0, Compañía, Sucursal, Refacción, Número de refacción y Marca sucursal no deben tener nulo, vacío, «(vacío)», «NULL» ni `*NA` (el «NA» sin asterisco es de homologación). Todo o nada: 10 si todas cumplen, 5 si alguna falla. Como Refacción y Número de refacción tienen miles de valores, cada dimensión se lee **por separado** (servidor + dimensión, indicador `existencia`) y no combinadas; un campo que no se puede leer no tumba el criterio y deja la lectura marcada como incompleta. Módulo `inventario_refacciones/nulos`; la calificación es la de Inventario Autos generalizada (`nulos_de`).
- **Número de refacción:** se busca por nombre en este orden: «Número Refacción», «Número de Refacción», «No Refacción», «Num Refacción», «Número de Parte», «Código Refacción» y, si no existe, **Codigo Parte**. La corrida imprime cuál usó. A confirmar.
- **Clientes sin campo de número:** si el cubo no trae ninguno de esos campos (sin Codigo Parte tampoco), el cubo **no se evalúa** para ese cliente: no hay criterios, no se guarda JSON y no se envía al backend. Se imprime «no se evalúa». Decisión del usuario. Al 2026-12-17 son 5: AUTOPOLIS, AUTOSUR, BRAVO, CAJEME y CAMPECHANA (ver `temp/numero_refaccion_por_cliente.xlsx`).
- **Formato de datos:** la misma regla de Venta Autos (campos con «FECHA» en el nombre, AAAA-MM-DD o 1900-01-01) más dos campos **llenos obligatoriamente**: Fecha Alta Refacción y Número Refacción (sin nulo, vacío, «NA», «*NA» ni «NULL»). Los lee `inventario_refacciones/formato_datos/datos.rs` con el indicador `existencia`. Para eso `venta_autos::formato_datos` ganó `formato_de_datos_con(.., es_obligatorio)`; Venta Autos e Inventario Autos no cambian.
- **Decisión sin confirmar:** en Fecha Alta Refacción el valor por defecto `1900-01-01` cuenta como lleno (la regla de fechas del cubo lo acepta). Si debe fallar, se cambia en `incumple_con`.
- **Pruebas:** nuevas en `inventario_refacciones` (nulos, formato, número de refacción) y en `venta_autos::formato_datos`. **No se compiló ni se ejecutó.**

## 42. Inventario Refacciones: prefijos en dimensiones claves

- **Fecha:** 2026-12-17 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Regla:** la misma de Venta Autos (`venta_autos::prefijos_claves`): la clave debe traer prefijo alfanumérico antes del primer guion (en SUNROAD, después). Por servidor, todo o nada: 10 o 5; DMS y cubo promedian. Solo cambia la dimensión: **Refacción** (`refaccion`), no Clientes. Se toman las refacciones del mes con existencia distinta de 0 (indicador `existencia`).
- **Dónde está:** `src/inventario_refacciones/prefijos_claves/` (reutiliza `venta_autos::prefijos_claves::datos::clientes_con_clave_de_vista` y `prefijos`), `salida::criterio_de_prefijos_de_refacciones`, y el bloque en `main::evaluar_inventario_refacciones`.
- **Consecuencia a vigilar:** las claves de Refacción de muchos clientes no traen guion (p. ej. AUTOPOLIS `51758070788`, CONTINENTAL `55372198AE`, PLASCENCIA_II `EH1434700`). Con la regla de Venta Autos, basta una sin prefijo en el mes para que el servidor saque 5. Vista en la muestra del catálogo, no medida por mes.
- **Redacción:** la nota y el motivo reutilizan el texto de Venta Autos («clientes del mes»); en Refacciones dicen «clientes», aunque el criterio mide refacciones. Pendiente de ajustar.

## 43. Inventario Refacciones: información actualizada

- **Fecha:** 2026-12-17 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Regla:** la de Inventario Autos por Fecha Entrada Inventario (escalones 10 / 9 / 8 / 7 / 5, con el día hábil anterior como referencia), aplicada a tres campos de fecha del cubo: **Fecha Última Venta** (`fecha-ult-venta`), **Fecha Última Compra** (`fecha-ult-compra`) y **Fecha Alta Refacción** (`fecha-alta-refaccion`). Por cada campo se toma la fecha máxima del servidor con existencia distinta de 0.
- **Servidor:** vale **10** solo si sus tres campos llegan al día hábil anterior (o después). **Cualquier falla da 5**: un campo en 9, 8 o 7, o sin fecha válida, deja al servidor en 5. Decisión del usuario (2026-12-17).
- **DMS y cubo:** promedian como en Inventario Autos. Un servidor sin movimientos en el último año no se califica.
- **Sin ruta A:** Inventario Refacciones no usa FechaFinOP ni la programación de medianoche; todos los servidores van por los tres campos.
- **Código:** `inventario_refacciones/informacion_actualizada/` (reescrito; antes era una copia de Venta Autos sin conectar). La función `escalon_de_ultima_fecha` se sacó de `inventario_autos::informacion_actualizada` para compartirla; Inventario Autos no cambia de resultado.
- **Lectura:** cada campo se lee por separado (servidor + fecha, indicador `existencia`, último año) y con `leer_filtrada_con_indicador`. Sin notas redactadas por Claude Code: el texto es fijo.
- **Pruebas:** 7 en el módulo nuevo (al día, campo vacío, hace dos meses, peor de tres, DMS y cubo, sin movimientos, unión por campo). **No se compiló ni se ejecutó.**

## 44. Objetivos Autos: homologación (Compañía, Sucursal y Tipo de venta)

- **Fecha:** 2026-12-17 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Cubo:** `objetivos-autos` (clave 30004 en Plasencia II; «Objetivos Autos»). Dimensiones usadas: servidor, `companias`, `sucursal` y `tipo-de-venta`. Indicador de lectura: `obj-vta-uds-al-dia` (Obj Vta Uds al Dia). Los nombres se tomaron del esquema de Plasencia II (solo lectura); otros clientes pueden variar.
- **Regla (skill `Objetivos_Autos/2-homologacion` y la global):** examen de 10 puntos **por DMS**; el cubo promedia sus DMS. Se excluyen primero las filas con Tipo de venta «Intercambio».
  - **2.1 Compañía y Sucursal llenas con sus subatributos** (5 puntos, 2.5 cada una): gana su mitad si ninguna fila tiene vacío, nulo, «NULL» o «NA»; si falla, la pierde. Subatributos = mismas dimensiones (igual que en Inventario Autos).
  - **2.2 Tipo de venta solo Flotilla o Menudeo** (5 puntos): gana 5 × (valores válidos / valores distintos), contando vacío y «NA» como valores distintos.
  - Calificación = suma redondeada al entero más cercano (la mitad sube).
- **Decisiones sin confirmar:**
  - El DMS se califica sobre **todas** sus filas, no como promedio de servidores (la skill dice «cada DMS es una evaluación aparte»). Cada servidor recibe su propio examen solo como detalle.
  - El cubo promedia los DMS con nota; un DMS sin filas que evaluar (todo Intercambio) queda sin nota.
  - El nombre del criterio es «Homologación» y el cubo se manda al backend como «Objetivos Autos» (ver §47).
- **Código:** `src/objetivo_autos/homologacion/` (examen puro + lectura), `artus.rs` (slug e indicador), `salida::criterio_de_homologacion_de_objetivo` y `CARPETA_DE_OBJETIVO_AUTOS`, y `main::evaluar_objetivo_autos` con `CUBOS=objetivos-autos`. Solo corre si el cubo se pide con `CUBOS`.
- **Pruebas:** 7 en `objetivo_autos::homologacion` (todo bien, compañía vacía con redondeo, tipo con valor no válido, NA como valor, Intercambio excluido, DMS sin nota, promedio de DMS). **No se compiló ni se ejecutó.**

## 45. Objetivos Autos: información duplicada (no aplica)

- **Fecha:** 2026-12-17 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Regla de la skill:** ningún VIN tiene un valor mayor a 1 en Unidades Vendidas.
- **Resultado:** **No aplica**, sin calificación y sin DMS, con el motivo «el cubo «Objetivos Autos» no trae VIN ni Unidades Vendidas». El esquema de Plasencia II (solo lectura) no tiene VIN ni un indicador de unidades vendidas: sus indicadores son metas (`obj-vta-uds-al-dia`, `obj-vta-al-dia`, etc.). La skill global dice que no se adivine el identificador.
- **Código:** `src/objetivo_autos/informacion_duplicada/` (motivo y regla), `salida::criterio_no_aplica` y el bloque en `main::evaluar_objetivo_autos`.
- **Pendiente:** si algún cliente trae VIN y Unidades Vendidas, habrá que implementar la regla de la skill global (venta neta por VIN y sucursal, 10 × (1 − duplicados / reales) con tope de 9). **No se compiló ni se ejecutó.**

## 46. Objetivos Autos: Nulls o *NA (todas las dimensiones) y Formateo de datos default

- **Fecha:** 2026-12-17 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Nulls o *NA:** la skill del cubo lista 4 dimensiones (Compañía, Sucursal, Nuevo / Usado, Marca Sucursal), pero se aplica la regla pedida para todos los cubos: el criterio revisa **todas las dimensiones que usan los criterios del cubo**. Son todas las del esquema menos el servidor y las de tiempo (Día, Mes, Año, Nombre Mes, Nombre Largo Mes): además de las 4, Tipo de venta, Tipo de vehículo, Vendedor, Fuente venta, Ciudad sucursal, Director marca, Tipo agencia y Orden sucursal (según el esquema de cada cliente). Ninguna debe traer nulo, vacío, «NULL» ni `*NA`. Código: `objetivo_autos/nulos`.
- **Formateo de datos default** (skill 6): 6.1 las demás dimensiones (todas menos Compañía, Sucursal y Tipo de venta) no pueden venir nulas ni en blanco (lo vacío es «NA»; el `*NA` es de Nulls); 6.2 Tipo de venta obligatorio (ni vacío ni «NA»). Sin fechas por omisión en este cubo. Código: `objetivo_autos/formateo_default`. El criterio se llama «Formato de datos» en el JSON.
- **Lectura compartida:** las dos calificaciones usan una sola lectura (una consulta por dimensión: servidor + dimensión, indicador `obj-vta-uds-al-dia`, mes en curso). Se omiten las filas con valor 0 en el indicador (así lee `leer_campo_con_indicador`); la skill dice «no excluyas nada», así que si hay *NA solo en filas con objetivo 0 no se verían.
- **Calificación:** todo o nada por servidor (10 / 5), DMS y cubo promedian, igual que Inventario Autos. La skill propone 10 × (1 − afectados / revisados) por DMS; no se usó para ser consistente con los demás cubos. Confirmado por el usuario (2026-12-17): todo o nada.
- **Cambio compartido:** `inventario_autos::nulos::nulos_de_con_regla` (regla de qué valor falla y textos de las notas); `nulos_de` la llama con la regla de siempre, así que Inventario no cambia.
- **Código viejo sin conectar:** `objetivo_autos/formato_datos` es una copia de la regla de fechas de Venta Autos y no corresponde a este cubo; no se usa.
- **Pruebas:** 3 en `objetivo_autos::nulos` y 5 en `objetivo_autos::formateo_default`. **No se compiló ni se ejecutó.**

## 47. Objetivos Autos: envío al backend

- **Fecha:** 2026-12-17 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Qué se hizo:** `evaluar_objetivo_autos` ya llamaba a `enviar_al_backend`; faltaba que el nombre coincidiera con el del backend. El frontend (`EVALUATED_CUBES` y `CRITERIA_OF_CUBE` de ProyectoIADCA) usa **«Objetivos Autos»** en plural, así que el cubo se manda con ese nombre (antes iba «Objetivo Autos»). La carpeta del JSON local es ahora `evaluaciones/objetivos autos/`.
- **Qué acepta el backend:** el cubo es texto libre, sin lista cerrada (`save_agent_evaluation_use_case.py`). Los criterios se ubican en su columna por nombre normalizado: «Homologación» → `homologation`, «Nulls, NA o vacíos» → `nulls_or_na`, «Formato de datos» → `data_format`. No hace falta cambiar el backend.
- **Criterios que llegan:** Homologación, Nulls o *NA y Formato de datos. «Información duplicada» es «No aplica» (sin calificación) y `cubo_para_enviar` la quita antes de mandar, porque el backend exige un número en cada criterio.
- **Lo que falta para completar el cubo en el frontend:** `CRITERIA_OF_CUBE` espera 5 criterios en «objetivos autos» (información actualizada, homologación, información duplicada, nulls o NA y formato de datos). Hoy llegan 3: falta **Información actualizada**, y Información duplicada queda sin nota por no aplicar.
- **Cómo probar sin tocar el backend:** `ENVIAR_EVALUACIONES=no`. **No se compiló ni se ejecutó.**
- **Pruebas:** las de `venta_autos::prefijos_claves` cubren la regla; no hay pruebas nuevas para el módulo de Refacciones. **No se compiló ni se ejecutó.**

## 48. Objetivos Servicio: homologación, duplicados, Nulls o *NA y Formateo de datos

- **Fecha:** 2026-12-17 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Cubo:** «Objetivos Servicio», slug `objetivos-servicio` (clave 30007 en Plasencia II), 21 dimensiones y 18 indicadores (metas: `obj-ordenes-reparacion`, `obj-vta-al-dia`…). El frontend (`evaluated-cubes.ts`) lo llama **«Objetivos Servicio»** (singular) y espera 5 criterios; se manda con ese nombre. JSON local: `evaluaciones/objetivos servicio/<CLIENTE>.json`. Se activa con `CUBOS=objetivos-servicio` (o `todos`). Código: `objetivo_servicios/{homologacion,informacion_duplicada,nulos,formateo_default}` y `evaluar_objetivo_servicio` en `main.rs`.
- **Homologación** (skill `Objetivos_Servicio/2-homologacion`): examen de 1 pregunta y 10 puntos por DMS: **Compañía y Sucursal llenas con sus subatributos** (5 cada una; nulo, vacío, «NULL» o «NA» en cualquier fila le quita su mitad). Suma redondeada al entero (10, 5 o 0); el cubo promedia sus DMS; la nota de cada servidor es informativa. A diferencia de Objetivos Autos no revisa Tipo de venta ni excluye «Intercambio» (la skill no lo pide). Los subatributos no se pueden leer por la API: solo se revisa que el campo no venga vacío. Indicador de lectura: `obj-vta-al-dia`, mes en curso.
- **Información duplicada:** «Ningún VIN tiene un valor mayor a 1 en Unidades Vendidas». El cubo no trae VIN ni Unidades Vendidas, así que queda **«No aplica»** con el motivo de la skill («el cubo «Objetivos Servicio» no trae VIN ni Unidades Vendidas»), sin calificación (igual que en Objetivos Autos, §45).
- **Nulls o *NA:** igual que Objetivos Autos (§46), sobre **todas las dimensiones de texto** menos el servidor y el tiempo, ahora incluido el **Tipo Venta Serv/Mostrador** (`tipo-venta-serv-most`). La skill lista 5 (Compañía, Sucursal, Tipo Venta Serv/Mostrador, Sub Tipo Venta, Marca Sucursal); además se revisan Asesor, Clase Tipo Orden, Ciudad Sucursal, Director Marca, Tipo Agencia y Orden Sucursal, que son las del Formateo. Se agregaron a las dimensiones de tiempo que no se revisan: Calendario 4-4-5, Calendario 5-4-4, Semana y Trimestre. Todo o nada por servidor (10 / 5).
- **Formateo de datos default:** igual que Objetivos Autos: 6.1 las demás dimensiones (todas menos Compañía y Sucursal y el Tipo Venta Serv/Mostrador) no pueden venir nulas ni en blanco (lo vacío es «NA»); 6.2 Tipo Venta Serv/Mostrador obligatorio (ni vacío ni «NA»). Sin fechas por omisión. `rol_de` reconoce «Tipo Venta Serv/Most» como obligatoria. En el JSON se llama «Formato de datos». Reutiliza `objetivo_autos::formateo_default::formateo_en` (nuevo; `formateo` lo llama con «Objetivos Autos»).
- **Backend:** igual que §47: el cubo es texto libre y los criterios se ubican por nombre. Llegan Homologación, Nulls o *NA y Formato de datos; Información duplicada no aplica y se quita al enviar; **Información actualizada** se conectó después sobre FechaFinOP (§50).
- **Pendiente por confirmar:** si Asesor y Clase Tipo Orden (metas sin asesor) deben revisarse en Nulls: hoy sí, por la regla «todas las dimensiones que usa el cubo».
- **Código viejo sin conectar:** `objetivo_servicios/formato_datos` e `informacion_actualizada` son copias de Venta Autos; no se usan.
- **Pruebas:** 6 en `objetivo_servicios::homologacion`, 2 en `nulos`, 3 en `formateo_default`. **No se compiló ni se ejecutó.**

## 49. Lealtad Predictivo: homologación, Nulls o *NA, los 4 tipos de razón de próximo servicio y prefijos de Clientes

- **Fecha:** 2026-12-17 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Cubo:** «Lealtad Predictivo», slug `lealtad-predictivo` (clave 30023 en Plasencia II). Se lee con el indicador `cantidad-de-vins` y el mes en curso. JSON local: `evaluaciones/lealtad predictivo/<CLIENTE>.json`. Se activa con `CUBOS=lealtad-predictivo` (o `todos`). Código: `lealtad_predictivo/{nulos,consideraciones_del_modelo,prefijos_claves}` y `evaluar_lealtad_predictivo` en `main.rs`.
- **Homologación:** el mismo examen de Objetivos Servicio (§48): Compañía y Sucursal llenas con sus subatributos, 10 puntos, 5 cada una, por DMS. Reutiliza `objetivo_servicios::homologacion` (`filas_con_indicador`, `homologacion_de`).
- **Nulls o *NA** (skill 3): Compañía, Sucursal, Marca Sucursal y **Razón Próximo Servicio** (la que este cubo agrega). Ninguna debe traer nulo, vacío, «NULL» ni `*NA`; todo o nada por servidor (10 / 5), DMS y cubo promedian. **El cubo de Plasencia II no trae «Marca Sucursal»** (solo «Marca», la del vehículo): una dimensión que el cubo no trae no se revisa y se avisa en consola. En Plasencia II la razón tiene los miembros «Mtto», «Primer Servicio», «Tiempo» y «*NA»: un servidor con filas en «*NA» saca 5 en Nulls.
- **Lealtad predictivo de todos los tipos** (skill 5, consideraciones del modelo): deben aparecer los 4 tipos de razón: **KMS, Tiempo, MTTO y Primer Servicio**. Valores distintos de Razón Próximo Servicio del DMS (todas las filas de sus servidores) comparados de forma literal (sin mayúsculas, acentos ni espacios); lo demás («*NA», vacío, «Mtto 6 meses») no suma y se anota. Califica 10 × (tipos / 4) redondeada (4 → 10, 3 → 8, 2 → 5, 1 → 3, 0 → 0). El examen de cada servidor es solo informativo; el cubo promedia sus DMS. Comparte la lectura de la razón con Nulls. En el JSON se llama **«Lealtad predictivo»** (el backend no reconoce «Lealtad predictivo de todos los tipos»: solo «lealtad predictivo todos los tipos» sin «de» y «lealtad predictivo»). En Plasencia II **no existe el valor «KMS»** (los miembros son Mtto, Primer Servicio, Tiempo y *NA), así que ese DMS sacaría 8 como máximo.
- **Prefijos en dimensiones claves:** igual que Venta Autos sobre la dimensión **Clientes** (prefijo antes del primer guion; SUNROAD después del último; todo o nada por servidor, 10 / 5), con los clientes del mes con `cantidad-de-vins` distinto de 0. Reutiliza la vista de `venta_autos::prefijos_claves::datos` (`lealtad_predictivo::prefijos_claves::vista`). La skill del cubo dice «no aplica por ahora» y el frontend (`CRITERIA_OF_CUBE["lealtad predictivo"]`) no lo cuenta; se implementó por petición del usuario. El backend sí lo guarda en la columna `prefixes` y su nota general promedia todas las columnas con nota, así que lo incluiría en el promedio general aunque el frontend no lo muestre. Puede tardar: Clientes es una dimensión grande.
- **Backend:** el cubo es texto libre; llegan Homologación, Nulls o *NA, Lealtad predictivo y Prefijos en dimensiones claves. **Información actualizada** se conectó después sobre FechaFinOP (§50).
- **Código viejo sin conectar:** `lealtad_predictivo/formato_datos` e `informacion_actualizada` son copias de Venta Autos; no se usan.
- **Pruebas:** 6 en `consideraciones_del_modelo`, 2 en `nulos`, y las de homologación de Objetivos Servicio. **No se compiló ni se ejecutó.**

## 50. Información actualizada de Objetivos Autos, Objetivos Servicio y Lealtad Predictivo (FechaFinOP de hoy)

- **Fecha:** 2026-12-17 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Regla (la dio el usuario):** en estos tres cubos la Información actualizada se mide con **FechaFinOP** (`fec-finop`) y, a diferencia de Inventario Autos, tiene que estar **forzosamente actualizada al día actual**: sin escalones y sin tolerancia del día hábil anterior ni de la programación de medianoche. Por servidor: **10** si tiene una FechaFinOP igual a la fecha exigida, **5** si no (la nota dice cuál es su última). El DMS y el cubo promedian. Un servidor sin filas en el último año queda sin nota.
- **De dónde sale:** de Artus, con las credenciales de cada cliente del `.env` (no de las ejecuciones del backend ni de eBavel; la skill `1-informacion-actualizada` habla de `fecha_fin_rango_carga` de eBavel, pero no se usa). El backend de DCA solo sirve, como en los demás criterios, para saber el DMS de cada servidor. Se lee una vez servidor × `fec-finop` con el indicador del cubo (`obj-vta-uds-al-dia`, `obj-vta-al-dia` y `cantidad-de-vins`) del último año hasta mañana, sin filtrar por valor del indicador. Las FechaFinOP posteriores a hoy no cuentan.
- **Fecha exigida:** hoy. **Supuesto mío, sin confirmar:** el domingo no corre carga, así que ese día se exige la del sábado (el resto de la semana, incluido el lunes, se exige la de hoy).
- **Cubos sin `fec-finop`:** el criterio no se califica ni se manda, solo se avisa en consola. Revisado en solo lectura con el `.env` (37 clientes): Plasencia II y Grupo M no la traen en ninguno de los tres cubos; ACASA y ADC no la traen en Lealtad Predictivo; Carmen y GPA no la traen en Objetivos Autos; Campechana no tiene el cubo de Lealtad Predictivo.
- **Código:** módulo nuevo `informacion_fin_op` (`leer`, `informacion_actualizada`, `fecha_requerida`, `REGLA_TEXTO`, 8 pruebas), `salida::criterio_de_informacion_de_fin_op` y `criterio_de_fin_op` en `main.rs`, llamado desde `evaluar_objetivo_autos`, `evaluar_objetivo_servicio` y `evaluar_lealtad_predictivo`. Es el primer criterio de cada cubo. El nombre «Información actualizada» ya lo reconoce el backend.
- **Pendiente:** los 5 criterios que espera el frontend en Objetivos Autos/Servicio ya están (la duplicada queda «No aplica»). Nada de esto se compiló ni se ejecutó.

## 51. CxC: información actualizada (Fecha), homologación, Nulls con Rango Antigüedad, formato de datos y prefijos

- **Fecha:** 2026-12-17 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Cubo:** «CxC», slug `cxc` (clave 30010 en Plasencia II), indicador `saldo` (lo traen los 36 clientes con el cubo). Se lee el mes en curso: el `dia` del cubo es una foto mensual (en Plasencia II, `2026/12/01`) y la dimensión **Fecha** trae la fecha de cada documento. JSON local: `evaluaciones/cxc/<CLIENTE>.json`. Se activa con `CUBOS=cxc` (o `todos`). Código: `src/cxc/{informacion_actualizada,homologacion,nulos,formateo_default,prefijos_claves}` y `evaluar_cxc` en `main.rs`. Las copias viejas de Venta Autos que había en `src/cxc/` (sin usar) se reemplazaron.
- **Todo por servidor (Company):** cada criterio califica por servidor, el DMS promedia a sus servidores y el cubo a sus DMS (en Homologación, el examen es por DMS, como en Objetivos). El mismo agrupado por servidor ya lo tenían Información actualizada, Homologación y Nulls de Objetivos Autos, Objetivos Servicio y Lealtad Predictivo.
- **Información actualizada** (usuario: se usa el campo **Fecha** y sí debe estar al día hábil anterior): por servidor, 10 si su Fecha más reciente llega al día hábil anterior (o después) y 5 si no; la nota dice su última Fecha. La fecha esperada usa la regla de lunes de los demás cubos (domingo, sábado o viernes, el primero con movimiento en las Fechas del cubo). Las Fechas posteriores a hoy no cuentan. Sale de Artus con las credenciales del `.env`, no de eBavel (la skill habla de `fecha_fin_rango_carga`, pero no se usa). Reutiliza los tipos de `informacion_fin_op` (§50).
- **Homologación:** examen de 10 por DMS: 2.1 Compañía y Sucursal llenas con sus subatributos (2.5 cada una) y 2.2 **Área de Negocio** solo con Autos Nuevos, Autos Seminuevos, Servicio, HyP y Refacciones (5 × válidos / distintos; vacío y NA cuentan como valores; se compara sin mayúsculas, acentos ni signos). No excluye filas (el cubo no trae Tipo de venta). **Plasencia II y otro cliente no traen Área de Negocio** (34 de 36 sí): ahí el examen se hace solo con 2.1 y se reescala a 10 (supuesto mío, sin confirmar).
- **Nulls o *NA:** las 6 de la skill (Compañía, Sucursal, Área de Negocio, Cliente, **Rango Antigüedad**, Marca Sucursal) más las que usan los otros criterios (Folio, Fecha y Fecha Venc). Una dimensión que el cubo no trae no se revisa. Ninguna debe traer nulo, vacío, NULL ni *NA; todo o nada por servidor (10 / 5).
- **Formato de datos:** 5.1 Fecha Venc sin fecha debe valer 1900-01-01 (nulo, vacío, NA u otra fecha de relleno de antes de 1900 es error); 5.2 las demás dimensiones vacías = NA, excepto las homologadas (Compañía, Sucursal, Área de Negocio); 5.3 **Folio, Cliente y Fecha** llenos (ni vacío ni NA; en Fecha tampoco 1900-01-01). Se revisan todas las dimensiones del cubo menos el servidor y las de tiempo (dia, mes, año, nombre-mes, nombre-largo-mes, semana, trimestre, calendarios, solo-*). Todo o nada por servidor (10 / 5), igual que Objetivos. Nulls y Formato leen cada dimensión una sola vez.
- **Prefijos en dimensiones claves:** Clientes, igual que Venta Autos (prefijo antes del primer guion; SUNROAD, después del último), con los clientes del mes con `saldo` distinto de 0. La skill dice «no aplica por ahora» y el frontend no lo cuenta para CxC (`BASIC_CRITERIA`, 4 criterios); se implementó por petición del usuario y el backend lo guarda en su columna de prefijos.
- **Cubos de clientes que no se podrán evaluar:** 7 clientes solo traen `razon-social` y ninguna dimensión de servidor (servidor/company/servidores); ahí `evaluar_cxc` da error, igual que los demás cubos. Cuesta tiempo: se leen una por una todas las dimensiones del cubo (hasta ~40), así que cada cliente toma muchas peticiones (a 120 por minuto). Una dimensión con más de 5000 valores en un servidor (Folio, Clientes) puede quedar «lectura incompleta» porque el `dia` mensual no deja repartir por día.
- **Pruebas:** 7 en información actualizada, 8 en homologación, 3 en nulos y 8 en formato de datos. **No se compiló ni se ejecutó.**


## 52. Finanzas (homologación, signos, Nulls, formato y consideraciones del modelo) y nuevo orden de ejecución

- **Fecha:** 2026-12-17 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Orden de ejecución (lo pidió el usuario):** `cargo run` ahora va **cubo por cubo** y, dentro de cada cubo, **clientes en orden alfabético** (ACASA, ADC, …; luego el siguiente cubo con ACASA otra vez). Orden de los cubos: 1 Objetivos Autos, 2 Objetivos Servicio, 3 Inventario Autos, 4 Inventario Refacciones («inventario servicios»), 5 Venta Autos, 6 CxC, 7 Venta vs inventario, 8 Lealtad Predictivo, 9 Venta Servicio y Refacciones, 10 Finanzas. **Venta vs inventario todavía no existe**: se avisa en consola y se omite. Sin `CUBOS` ahora se corren **todos** (antes solo Venta Autos y Venta Servicio); `CUBOS=cxc,finanzas` y `SOLO_CLIENTES` siguen limitando. Código: `ORDEN_DE_CUBOS` y `evaluar_un_cubo` en `main.rs`.
- **Cubo:** «Finanzas», slug `finanzas` (clave 30021 en la mayoría; 30019/30020/30025 en otros). 34 clientes lo traen (Carmen y Campechana no). **GPA, REFRAN y SUNROAD tienen el cubo vacío en todos los meses**: sus criterios salen «No aplica» y sin nota. JSON local: `evaluaciones/finanzas/<CLIENTE>.json`. Indicadores: `saldo-final`, `saldo-mensual` y `saldo-inicial`. El `dia` es una foto mensual (día 1) con saldos acumulados del año.
- **Mes que se evalúa:** el **mes más reciente con datos** del cubo (el mes en curso si ya se cargó); la nota de cada servidor dice cuál fue. Se lee desde el 1 de enero (del año anterior si es enero o febrero). Homologación, Nulls, Formato y Cuentas por mapear usan la ventana de ese mes.
- **Homologación:** el examen de 10 de Objetivos Servicio/Lealtad (2.1 Compañía y Sucursal llenas, 5 cada una; por DMS), con las filas del mes con Saldo Final distinto de 0.
- **Información negativa o positiva (los saldos concuerdan con su signo):** por compañía y rubro, el Saldo Final del mes (sumando reportes). **La tabla de signos es mía, sin confirmar** (la skill dice que el usuario la daría y no existe): Activo…, Otros Activos y Ventas… en positivo; Pasivo…, Capital…, Costo(s)… y Gastos… en negativo; no cuentan (se anotan) las cuentas complementarias, depreciación acumulada, utilidades, EBITDA, productos y gastos financieros, costo integral y cualquier rubro con otro nombre. Un saldo de ±0.5 concuerda con cualquier signo. Por servidor todo o nada (10 / 5, como los demás criterios; la skill pedía 10 × correctos/revisados); sin rubros con signo conocido, queda sin nota.
- **Nulls o *NA:** las 11 de la skill (Compañía, Sucursal, Marca Sucursal, Agrupador Nivel 1 a 4, Rubro, Rubro Global, Reporte y Área de Negocio) más Cuenta Contable y sus Niveles (las usa el Formato). Una dimensión que el cubo no trae no se revisa (Marca Sucursal falta en 6 clientes; Plasencia II llama `area-negocio` al Área). Solo filas con Saldo Final distinto de 0. Todo o nada por servidor (10 / 5).
- **Formato de datos:** igual que los demás (dimensiones vacías = NA; Compañía y Sucursal homologadas, no se revisan) y **Cuenta Contable y sus Niveles llenos obligatoriamente** (ni vacío ni NA). Sin regla de fechas 1900. **Riesgo:** un Nivel alto (4 a 6) puede venir en NA en cuentas con pocos niveles; se aplica tal como se pidió. Todo o nada por servidor.
- **Consideraciones del modelo** (no son puntos de criterio; salen en el JSON con los nombres que el backend y el frontend ya reconocen, y se califican con las fórmulas de la skill, con crédito parcial):
  - **Cuentas por mapear:** no debe haber cuentas con saldo y Reporte NA. Por servidor: 10 × (1 − cuentas sin mapear / cuentas con saldo), redondeado.
  - **Balanceo de finanzas:** por compañía, suma del Saldo Final de los reportes de Balance (nombre que empieza con BALANCE o BG). Exactamente 0 (±0.5) vale 1; dentro de −10 y 10 vale 0.9; fuera, 0. Servidor: 10 × promedio de sus compañías.
  - **Saldo mensual final:** por compañía/rubro, Saldo Mensual Acumulado = Saldo Inicial del primer mes del año en el cubo + Σ Saldo Mensual hasta el mes evaluado; se compara con el Saldo Final del mes (check si la resta es 0 ±0.5). **Sumar el saldo inicial es interpretación mía** (en Plasencia II las cuentas de resultados cuadran sin él, pero las de balance arrastran saldo del año anterior). Servidor: 10 × combinaciones en check / revisadas.
- **Información actualizada (la pidió el usuario después):** con **FechaFinOP** (`fec-finop`), igual que Objetivos y Lealtad (§50): forzosamente al día actual (el domingo se exige la del sábado), 10 / 5 por servidor, DMS y cubo promedian; lee de Artus con `saldo-final`, no de eBavel. Es el primer criterio del JSON. Si el cubo del cliente no trae `fec-finop`, se avisa y no se manda.
- **No incluye Prefijos** (el usuario no los pidió): el frontend cuenta 9 criterios para Finanzas, así que ese aparecerá vacío.
- **Código:** `src/finanzas/{homologacion,signos,nulos,formateo_default,consideraciones}` (el `mod.rs` trae la lectura de saldos y los tipos comunes), `salida::criterio_de_finanzas`, `CARPETA_DE_FINANZAS` y `evaluar_finanzas` en `main.rs`. Se borraron las copias viejas de Venta Autos de `src/finanzas`. Costo: Nulls/Formato leen cada dimensión del cubo (hasta ~30) por cliente.
- **Pruebas escritas:** en `mod.rs` (dinero, ventana del mes, redondeo), `signos` (7), `consideraciones` (8), `nulos` (3) y `formateo_default` (5). **No se compiló ni se ejecutó nada.**

## 53. Venta vs inventario (solo Información actualizada) y cubos vacíos sin nota

- **Fecha:** 2026-12-18 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Cubo:** el usuario pidió «Venta vs inventario». **Supuesto mío, sin confirmar:** en Artus es **«Ventas vs Días Inv Mayor»** (slug `ventas-vs-dias-inv-mayor`, claves 30017/30018/30023; lo traen 34 clientes, no Campechana ni Difrenosa). No hay otro cubo con ese nombre, no existe skill de este cubo y en Plasencia I su servidor se llama literalmente «Venta vs Inv». Cada fila es una venta con el inventario de donde salió (VIN, sucursal y fecha de alta del inventario, días en inventario, diferencia de días). Indicador de existencia: `unidades-en-inventario-disp`. JSON local: `evaluaciones/venta vs inventario/<CLIENTE>.json`. Se activa con `CUBOS=venta-vs-inventario` (o todos); es el 7.º de `ORDEN_DE_CUBOS`.
- **Criterios (4):** **Información actualizada** con FechaFinOP, igual que Objetivos Autos (§50): 10 / 5 por servidor; `fec-finop` no existe en el cubo de ADC, Grupo M y Plasencia II: ahí no se califica y solo se avisa. **Homologación:** Compañía y Sucursal llenas con sus subatributos (el mismo examen de Objetivos Servicio, `venta_vs_inventario::homologacion`). **Nulls o *NA:** todas las dimensiones de texto del cubo (menos el servidor y las de tiempo `dia`, `mes`, `ano`) sin NULL, `*NA` ni vacíos. **Formato de datos:** lo mismo que los demás cubos (vacío = `NA`; Compañía y Sucursal las revisa Homologación). Todo o nada por servidor (10 / 5); el DMS promedia a sus servidores y el cubo a sus DMS. Homologación, Nulls y Formato leen el **mes en curso** (del día 1 a hoy), como Objetivos Servicio, con `unidades-en-inventario-disp` distinto de 0. No lleva duplicada ni prefijos (el usuario no los pidió). Se borraron las copias viejas de Venta Autos de `src/venta_vs_inventario`.
- **Frontend (ProyectoIADCA):** «Venta vs Inventario» se agregó a `EVALUATED_CUBES` y a `CRITERIA_OF_CUBE` (4 criterios, como CxC).
- **Cubo vacío ya no saca 5:** un criterio sin ningún DMS (no hubo filas que calificar) saca ahora **sin nota** con su motivo. Antes, Nulls y Formato de datos de un cubo vacío (p. ej. Carmen en Objetivos Servicio) quedaban en 0 y el piso mínimo de 5 de `salida` los convertía en un 5 sin DMS. El arreglo está en `salida::cubo`.
- **Criterios sin nota ya se mandan y se ven (cambio en ProyectoIADCA, que no es repo git):**
  - **Rust:** `backend::envio_de_evaluaciones::cubo_para_enviar` ya **no descarta** los criterios con `calificacion: null`; el JSON enviado es el mismo que el local.
  - **Backend:** `AgentCriterionRequest.calificacion` acepta `null`; `AgentCriterionCommand.score` y `StoredCriterion.score` son `float | None`; `SaveAgentEvaluationUseCase._save_group` guarda el criterio sin nota con su motivo y su detalle (su columna de nota queda vacía; `merge_scores` acepta `None`). Si ningún criterio trae DMS (cubo vacío), la evaluación se guarda en **cada DMS del cliente que tiene ese cubo en su catálogo de tareas** (o, si no lo dice, en cada DMS del cliente) y solo si no hay ninguno, sin DMS.
  - **Frontend:** `CriterionScoreDetail` y `DmsCriterionServers` muestran el motivo («Por qué salió») cuando el criterio no tiene nota ni detalle por servidor; la celda «—» lleva el motivo como título.
  - **Ojo:** el frontend cuenta como 0 un criterio sin nota que no diga exactamente «No aplica» (`points ?? 0`): el cubo vacío sale con calificación baja, pero ahora con su motivo.
- **Pruebas:** en Rust se agregaron las de `venta_vs_inventario` y la de `cubo_para_enviar`; **no se compiló ni se ejecutó nada del agente Rust**. En ProyectoIADCA se corrió `pytest tests/load_evaluations tests/cube_evaluation_detail` (127 pasan), `tsc` (limpio) y `vitest` de la vista de evaluación (pasan).

## 54. Objetivos Autos y Objetivos Servicio: información actualizada según el diagrama por DMS

- **Fecha:** 2026-12-23. Sustituye a la regla «FechaFinOP de hoy» (§50) **solo** en Objetivos Autos y Objetivos Servicio. Lealtad Predictivo, Finanzas y Venta vs Inventario siguen con la regla estricta; CxC sigue con el campo `Fecha`.
- **Ruta por servidor:** SIA, QUITER e INTEGRAL, y los cubos sin `fec-finop`, usan la fecha máxima de Fecha Entrada Inventario (ruta B). Los demás usan FechaFinOP (ruta A). Los cubos de Objetivos no traen `fecha-entrada-inventario`: se lee del cubo Inventario Autos del mismo cliente.
- **Ruta A:** hoy = OK (10); día hábil anterior = OK si el servidor corre antes de medianoche, si no MAL (5); más antigua = MAL.
- **Ruta B:** día hábil anterior (o después) 10; últimos 7 días hábiles 9; mes actual 8; mes anterior 7; otro caso 5. Nunca MAL.
- **Sin la fecha de su ruta:** «SIN DATO», sin nota.
- **Día hábil anterior:** el del calendario (lunes a sábado). No se recorre según el movimiento. Inventario Autos (§38) usa desde esta fecha el mismo calendario: antes, con un solo servidor, su última fecha terminaba contando como «día hábil anterior» (Huerpel: 10 en vez de 9). El calendario salta domingos, los festivos oficiales (art. 74 LFT) y los que se acostumbran en México (Jueves y Viernes Santo, 5 de mayo, 2 de noviembre, 12, 24 y 31 de diciembre; `calendario::es_festivo`); otros días no laborables van en `DIAS_FESTIVOS` (`2026-12-24,2027-03-25`) del `.env`. La regla estricta de Lealtad Predictivo, Finanzas y Venta vs Inventario no cambia: sigue pidiendo la FechaFinOP de hoy (el domingo, la del sábado), aunque sea festivo.
- **Salida:** la consola imprime una tabla con servidor, DMS, campo usado, fecha evaluada, resultado y regla aplicada.
- **Implementación:** `main::criterio_del_diagrama` y `salida::criterio_de_informacion_por_diagrama`; la calificación es la de `inventario_autos::informacion_actualizada`.

## 55. Por qué salió cada calificación: lo escribe el agente, el backend solo lo muestra

- **Fecha:** 2026-12-23.
- Cada servidor de cada criterio sale con `nota` (el porqué en palabras), `explicacion` (una línea por cosa que no cumplió, con sus cifras) y `resumen` (lo mismo en una línea, para la tabla del DMS). Un servidor sin registros también dice por qué no se califica.
- `explicacion` y `resumen` se llenan en un solo lugar, `salida::cubo` (módulo `explicacion`), para los diez cubos.
- «Información actualizada» de Venta Autos y Venta Servicio y Refacciones ahora trae nota en los servidores calificados. El motivo de Venta Autos decía «vale 0»; la calificación que se pone es 5.
- El JSON nunca guarda menos de 5. Cuando la cuenta da menos (p. ej. «Calificación 0» en Finanzas), la nota y el motivo dicen que queda en 5. Los textos de Venta Servicio y Refacciones ya dicen 5.
- ProyectoIADCA muestra esos campos tal cual. Solo redacta texto propio para las evaluaciones guardadas antes de este cambio; se ve en el monitor al desplegar ese backend.

## 56. Límite de peticiones de Artus: reintentos y ritmo reducido

- **Fecha:** 2026-12-23. En Huerpel, Artus respondió «Límite: 120 req/min» y «Venta Autos» falló: la consulta de actividad por servidor no reintentaba ante un 429 y las demás esperaban en total 30 s, menos que la ventana de un minuto.
- Toda consulta a Artus reintenta hasta 8 veces, esperando 5 s más cada vez (tope 30 s).
- Tras un 429 el proceso va a la mitad de su ritmo durante 2 minutos (de 240 a 120 por minuto).
- Implementación: `red::esperar_por_429`, `red::enviar_con_reintentos` y `artus.rs`.

## 57. Plasencia y Plasencia II: cada cliente a su cuenta del backend

- **Fecha y hora:** 2026-12-28 20:04 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (usuario de GitHub conectado)
- **Descripción:** `PLASCENCIA_I` quedaba igual de parecido a «Plasencia» que a «Plasencia II» y el desempate elegía el nombre más largo, así que sus evaluaciones se guardaban en Plasencia II y usaban sus DMS. Ahora los dos van en una tabla fija y un empate por parecido no elige cuenta.
- El 2026-12-28 se actualizó el ejecutable de la copia instalada y se reenviaron los dos clientes.
- El backend conserva los criterios y DMS que no llegan en un reenvío: en Plasencia II quedaron restos de ese día (Homologación, Formato de datos e Información duplicada en la fila TXT de Venta Servicio y Refacciones; Información actualizada en Lealtad Predictivo y Venta vs inventario).

## 58. Inventario Refacciones: basta una fecha al día para valer 10

- **Fecha y hora:** 2026-12-28 21:00 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** En «Información actualizada» el servidor vale **10** si Fecha Última Venta **o** Fecha Última Compra **o** Fecha Alta Refacción llega al día hábil anterior; vale **5** solo si ninguna de las tres llega. Sustituye a la regla de la sección 43 (antes exigía las tres). Cada campo sigue mostrando su escalón en la nota, y la nota dice en cuál campo está al día. Cambian el texto de la regla, el motivo del cubo y las pruebas. Las evaluaciones ya guardadas no cambian hasta volver a correr el agente.

## 59. Periodo cerrado: del día 1 del mes de ayer hasta ayer

- **Fecha y hora:** 2026-12-30 09:30 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** La información se evalúa cerrada al día anterior. Los criterios que leen datos (homologación, nulos, formato, duplicados, negativa o positiva, consideraciones, prefijos) usan del día 1 del mes de ayer hasta ayer; el día 1 de cada mes revisa el mes que terminó, completo (el 1 de enero: del 1 al 31 de diciembre). Antes se leía del día 1 del mes en curso hasta hoy, y el día 1 casi no había datos.
- «Información actualizada» no cambia de regla y sigue leyendo hasta hoy, pero empieza en el inicio de ese periodo, y el «mes en curso» de los escalones (Inventario Autos y Refacciones) es el del periodo. FechaFinOP sigue exigiendo la fecha de hoy.
- Finanzas elige el mes más reciente con saldos hasta ayer.
- El resumen de Refacciones solo explica «ninguno de sus tres campos está al día» si algún servidor sacó menos de 10.
- Las mismas dos reglas (periodo cerrado y basta una de las tres fechas, sección 58) quedaron en las skills del evaluador de Claude Code (`ProyectoIADCA/.claude/agent_breinit_dca`, fuera de este repositorio).
- El instalador de `dist` que existía se armó antes de la sección 58 y llevaba la regla anterior: los equipos instalados con él deben reinstalar con el nuevo.


## 60. «Nulls, NA o vacíos» abarca todo lo que se usa en la evaluación

- **Fecha y hora:** 2026-12-30 10:00 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Descripción:** Si cualquier criterio de un cubo usa un campo y ahí hay un nulo, un vacío, «NULL» o `*NA`, «Nulls, NA o vacíos» baja también. El caso que lo destapó: en CESLO, servidor SEAT LOMAS de Inventario Refacciones, «Formato de datos» sacaba 5 por un `*NA` en Fecha Ult Compra y Fecha Ult Venta, y «Nulls» sacaba 10 porque no leía las fechas. El «NA» sin asterisco sigue siendo de homologación.
- Lo que se sumó en cada cubo:
  - Inventario Refacciones: los campos de fecha.
  - Inventario Autos: lo que Formato de datos ve en filas sin existencia (los campos ya estaban).
  - Venta Autos: VIN, tipo de movimiento y los campos de fecha.
  - Venta Servicio y Refacciones: Marca sucursal, Clase Tipo Orden, folio de orden, folio de factura, tipo de movimiento y los campos de fecha.
  - CxC y Finanzas: todas las dimensiones del cubo menos el servidor y las de tiempo (su Formato de datos ya las revisaba y le dejaba el `*NA` a Nulls).
  - Lealtad Predictivo: FechaFinOP.
  - Objetivos Autos, Objetivos Servicio y Venta vs inventario: sin cambio, ya revisaban todas.
- Se reutiliza lo que los demás criterios ya leyeron (`inventario_autos::nulos::sumar_campos`); la única lectura nueva es FechaFinOP en Lealtad. Lo que lee Formato de datos cuenta aunque la fila no tenga existencia ni venta; lo de duplicados, negativa o positiva y homologación, solo con unidades distintas de 0. Si una de esas lecturas llega incompleta, «Nulls» se marca incompleto.
- Las skills `nulls-o-na` del evaluador de Claude Code (fuera de este repositorio) quedaron con la misma regla.
- Las calificaciones de «Nulls» bajan donde había huecos sin revisar. Lo ya enviado al backend conserva la regla anterior hasta que se vuelva a enviar.

## 61. Objetivos Autos y Objetivos Servicio: criterios nuevos, iguales para los dos

- **Fecha:** 2026-12-30 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- **Sustituye**, solo en estos dos cubos, a las secciones 44, 46, 48, 50 y 54.
- **Paso 1:** el periodo (del 1 del mes de ayer hasta ayer) se lee una vez con todas las dimensiones del cubo y se guarda en la BD temporal; de ahí salen los criterios. No entran las del calendario de Artus (Día, Mes, Año, Semana, Mes GM…): `dia` llega como AAAA/MM/DD, y los Calendarios y `mes-gm` pueden no traer valores (juntarlos deja la consulta sin filas; a CAJEME `mes-gm` le daba 0 filas en Autos). Como seguro, si la consulta ancha trae menos que la de solo servidor, ese cliente no se califica y sale como error (cuesta una petición más por cliente y cubo).
- **Información actualizada:** solo FechaFinOP, para todos los DMS (ya no se usa Fecha Entrada Inventario con SIA, QUITER e INTEGRAL). Hoy = 10; día hábil anterior y el servidor corre antes de medianoche = 10; cualquier otro caso = 5. Cubo sin `fec-finop`: «No aplica», sin nota. El día 1 de cada mes se consultan además las filas de hoy, porque la FechaFinOP del mes cerrado ya no cambia.
- **Homologación:** por servidor, Compañía, Sucursal, Marca Sucursal, Nuevo / Usado y Tipo de venta sin «NA» (o «N/A»). El `*NA` y los vacíos son de Nulls. Ya no hay examen por DMS, ni Flotilla o Menudeo, ni exclusión de Intercambio.
- **Nulls o *NA:** todas las dimensiones leídas, sin NULL, vacíos, espacios, «NULL» ni `*NA`, incluidas las filas con meta en 0.
- **Formato de datos:** solo los campos de fecha (nombre con «Fecha» o «Fec_»): AAAA-MM-DD o 1900-01-01. Cubo sin campos de fecha: «No aplica». Ya no revisa «vacío = NA» ni Tipo de venta obligatorio.
- **Calificación:** cada servidor vale 10 o 5 y cada criterio es la suma de sus servidores entre cuántos se calificaron (`salida::promediar_por_servidor`), no el promedio de los DMS.
- **Notas de lo que no se evalúa** (`reglas::explicar_lo_no_evaluado`): cada servidor sin calificación dice en su nota por qué, en lenguaje sencillo (no tiene datos en el periodo, sus datos no traen la fecha de carga o ninguna fecha, su fecha de carga es posterior a hoy, o no se pudo consultar), y el motivo del criterio los nombra («Sin evaluar: …»). Cuando un criterio no puede evaluar a nadie, también se listan los servidores, sin calificación.
- **Información duplicada** sigue como «No aplica». «Información negativa o positiva» no se evalúa en estos cubos.
- **Código:** `objetivo_autos::reglas` y `main::evaluar_objetivos` (una sola función para los dos cubos). Se borraron `formateo_default`, `nulos` y `formato_datos` de los dos cubos.
- Las skills del evaluador de Claude Code (`ProyectoIADCA/.claude/agent_breinit_dca`, fuera de este repositorio) no se tocaron.

## 62. Versión 1.0.1: el instalador se llama Rust_Evaluador_v1.0.1.exe

- **Fecha:** 2026-12-30 (hora de México, UTC−6)
- **Quién lo hizo:** alan-martinez-breinit (con Claude)
- La versión está en `Cargo.toml` (y en `instalador/Cargo.toml`); `crear_instalador.ps1` la usa para nombrar el instalador. El agente y el instalador la muestran al arrancar.
- Lleva los cambios de la sección 61. El agente instalado conserva el nombre `rust_agente.exe`, así que la tarea programada no cambia.
