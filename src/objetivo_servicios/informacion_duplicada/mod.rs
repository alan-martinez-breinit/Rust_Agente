//! Criterio «Información duplicada» del cubo «Objetivos Servicio» (skill `Objetivos_Servicio/3-informacion-duplicada`).
//!
//! La regla pide que ningún VIN tenga un valor mayor a 1 en Unidades Vendidas. Este cubo no trae VIN ni Unidades Vendidas
//! (su esquema tiene metas: `obj-ordenes-reparacion`, `obj-vta-al-dia`… y ninguna dimensión de VIN), así que el criterio es
//! «No aplica»: sin calificación, con el motivo que dice la skill. La skill global manda que no se adivine un
//! identificador que el cubo no trae.

/// Motivo del «No aplica», tal como lo pide la skill del cubo.
pub const MOTIVO: &str = "Objetivos Servicio no trae número de serie (VIN) ni unidades vendidas, así que no hay cómo saber si algo está repetido";

/// Regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Ningún VIN tiene un valor mayor a 1 en Unidades Vendidas (venta neta: factura +1, cancelación −1; excluye Intercambio). Este cubo no trae VIN ni Unidades Vendidas.";
