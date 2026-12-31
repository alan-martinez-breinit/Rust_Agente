//! Criterio «Información duplicada» del cubo «Objetivos Autos» (skill `Objetivos_Autos/3-informacion-duplicada`).
//!
//! La regla pide que ningún VIN tenga un valor mayor a 1 en Unidades Vendidas. Este cubo no trae VIN ni Unidades Vendidas
//! (su esquema tiene metas: `obj-vta-uds-al-dia` y similares, sin VIN), así que el criterio es «No aplica»: sin calificación,
//! con el motivo que dice la skill. La skill global manda que no se adivine un identificador que el cubo no trae.
//!
//! Si algún cliente llegara a traer VIN y Unidades Vendidas, habría que implementar el cálculo de la skill global
//! (identificador, venta neta con signo y tope de 9 con duplicados).

/// Motivo del «No aplica», tal como lo pide la skill del cubo.
pub const MOTIVO: &str = "Objetivos Autos no trae número de serie (VIN) ni unidades vendidas, así que no hay cómo saber si algo está repetido";

/// Regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Ningún VIN tiene un valor mayor a 1 en Unidades Vendidas (venta neta: factura +1, cancelación −1; excluye Intercambio). Este cubo no trae VIN ni Unidades Vendidas.";
