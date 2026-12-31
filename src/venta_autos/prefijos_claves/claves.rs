//! La clave real de cada cliente del mes.
//!
//! `query.php` devuelve en la dimensión Clientes el **nombre** (la descripción) y no la clave, y el prefijo vive
//! en la clave (`BDI-107273`, `S15-C013295`). Para saber la clave de cada cliente del mes se usa el catálogo
//! (`members.php`, que trae clave y descripción) y, cuando un mismo nombre tiene claves con y sin prefijo, un
//! filtro por clave en `query.php` que dice en qué servidores vendió cada clave.
//!
//! Esta parte es pura: recibe lo ya leído y decide la clave de cada cliente de cada servidor.

use std::collections::{BTreeMap, BTreeSet};

use crate::venta_autos::prefijos_claves::{FilaDeCliente, Formato, clave_valida};

/// La clave «sin cliente» de Artus (cliente vacío). No es un cliente: no entra en el criterio de prefijos.
pub const CLAVE_SIN_CLIENTE: &str = "*NA";


/// Un cliente del mes de un servidor, tal como lo devuelve `query.php`: con su nombre.
#[derive(Debug, Clone)]
pub struct ClienteDelMes {
    pub servidor: String,
    pub descripcion: String,
}

/// Mayúsculas, sin comillas de alrededor y con los espacios colapsados: para comparar el nombre de una consulta
/// con el del catálogo, que a veces trae comillas.
pub fn normalizar(descripcion: &str) -> String {
    let sin_comillas = descripcion.trim().trim_matches('"').trim();
    sin_comillas.split_whitespace().collect::<Vec<_>>().join(" ").to_uppercase()
}

/// Los clientes del mes: uno por servidor y nombre, los que tienen **al menos un registro con unidades distintas de
/// cero**. No se suma ni se resta: un cliente con +1 y −1 en el mes tiene dos registros distintos de cero y cuenta.
pub fn clientes_del_mes(filas: &[(Option<String>, Option<String>, f64)]) -> Vec<ClienteDelMes> {
    let mut vistos: BTreeSet<(String, String)> = BTreeSet::new();
    for (servidor, descripcion, unidades) in filas {
        if !unidades_distintas_de_cero(*unidades) {
            continue;
        }
        let servidor = servidor.clone().unwrap_or_else(|| "(sin servidor)".to_string());
        let descripcion = descripcion.clone().unwrap_or_else(|| "(sin nombre)".to_string());
        vistos.insert((servidor, descripcion));
    }
    vistos
        .into_iter()
        .map(|(servidor, descripcion)| ClienteDelMes { servidor, descripcion })
        .collect()
}

/// Un registro cuenta cuando sus unidades son distintas de cero (positivas o negativas).
pub fn unidades_distintas_de_cero(unidades: f64) -> bool {
    unidades.abs() > 1e-9
}

/// Las claves del catálogo cuyo nombre es exactamente `descripcion` (sin repetir).
pub fn claves_con_la_descripcion(miembros: &[(String, String)], descripcion: &str) -> Vec<String> {
    let buscada = normalizar(descripcion);
    let mut claves: Vec<String> = Vec::new();
    for (clave, nombre) in miembros {
        if normalizar(nombre) == buscada && !claves.contains(clave) {
            claves.push(clave.clone());
        }
    }
    claves
}

/// Un nombre de cliente «NA» está mal homologado: lo que decide es la clave. Si su clave con prefijo cumple, pasa y se avisa.
pub fn es_nombre_na(descripcion: &str) -> bool {
    normalizar(descripcion) == "NA"
}

fn claves_de(descripcion: &str, candidatas: &BTreeMap<String, Vec<String>>, formato: Formato) -> Vec<String> {
    if let Some(claves) = candidatas.get(descripcion).filter(|claves| !claves.is_empty()) {
        // Si todas las claves del nombre coinciden en validez (todas con prefijo o todas sin él), saber cuál vendió
        // en cada servidor no cambia el veredicto: se usa una sola representativa. Así un nombre con 158 claves no
        // gasta 158 peticiones de verificación (con 668 claves ambiguas eran 334 s de la corrida).
        if claves.len() > 1 {
            let validez = clave_valida(&claves[0], formato);
            if claves.iter().all(|clave| clave_valida(clave, formato) == validez) {
                return vec![claves[0].clone()];
            }
        }
        return claves.clone();
    }
    if descripcion.trim() == CLAVE_SIN_CLIENTE {
        return vec![CLAVE_SIN_CLIENTE.to_string()];
    }
    Vec::new()
}

/// Si una clave vendió en ese servidor. Una clave sin verificación (el nombre tiene una sola clave) se da por vendida.
fn vendio_en(clave: &str, servidor: &str, servidores_de_clave: &BTreeMap<String, BTreeSet<String>>) -> bool {
    match servidores_de_clave.get(clave) {
        Some(servidores) => servidores.contains(servidor),
        None => true,
    }
}

/// Las claves de los nombres que tienen más de una clave: hay que saber en qué servidores vendió cada una, porque un
/// mismo nombre puede tener claves de otros servidores (p. ej. «HYI-…» de Hyundai Interlomas en Hyundai Santa Fe).
pub fn claves_por_verificar(
    clientes: &[ClienteDelMes],
    candidatas: &BTreeMap<String, Vec<String>>,
    formato: Formato,
) -> BTreeSet<String> {
    let mut por_verificar = BTreeSet::new();
    for cliente in clientes {
        let claves = claves_de(&cliente.descripcion, candidatas, formato);
        if claves.len() > 1 {
            por_verificar.extend(claves);
        }
    }
    por_verificar
}

/// Las claves que hay que verificar de cada nombre (solo los nombres con más de una clave, ver `claves_por_verificar`).
/// El nombre va normalizado y sus claves ordenadas y sin repetir.
pub fn claves_a_verificar_por_nombre(
    clientes: &[ClienteDelMes],
    candidatas: &BTreeMap<String, Vec<String>>,
    formato: Formato,
) -> BTreeMap<String, Vec<String>> {
    let mut por_nombre: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for cliente in clientes {
        let claves = claves_de(&cliente.descripcion, candidatas, formato);
        if claves.len() > 1 {
            por_nombre.entry(normalizar(&cliente.descripcion)).or_default().extend(claves);
        }
    }
    por_nombre.into_iter().map(|(nombre, claves)| (nombre, claves.into_iter().collect())).collect()
}

/// Reparte las verificaciones en lotes de como mucho `tamano` claves. Cada lote lleva UNA clave por nombre: en una
/// consulta la dimensión de Clientes sale con su nombre, no con su clave, así que con una sola clave por nombre cada
/// fila del resultado es de esa clave. Por ronda se toma la clave número r de cada nombre. Devuelve (clave, nombre).
pub fn lotes_de_verificacion(por_nombre: &BTreeMap<String, Vec<String>>, tamano: usize) -> Vec<Vec<(String, String)>> {
    let mut lotes = Vec::new();
    let maximo = por_nombre.values().map(Vec::len).max().unwrap_or(0);
    for ronda in 0..maximo {
        let de_la_ronda: Vec<(String, String)> = por_nombre
            .iter()
            .filter_map(|(nombre, claves)| claves.get(ronda).map(|clave| (clave.clone(), nombre.clone())))
            .collect();
        lotes.extend(de_la_ronda.chunks(tamano.max(1)).map(<[(String, String)]>::to_vec));
    }
    lotes
}

/// Los servidores donde vendió cada clave de un lote, a partir de sus filas (servidor, descripción del cliente,
/// unidades). Solo cuentan las filas con unidades distintas de cero. Una clave sin filas queda con un conjunto vacío.
pub fn servidores_de_lote(
    filas: &[(Option<String>, Option<String>, f64)],
    lote: &[(String, String)],
) -> BTreeMap<String, BTreeSet<String>> {
    let por_nombre: BTreeMap<String, &str> = lote.iter().map(|(clave, nombre)| (normalizar(nombre), clave.as_str())).collect();
    let mut resultado: BTreeMap<String, BTreeSet<String>> =
        lote.iter().map(|(clave, _)| (clave.clone(), BTreeSet::new())).collect();
    for (servidor, descripcion, unidades) in filas {
        let (Some(servidor), Some(descripcion)) = (servidor, descripcion) else {
            continue;
        };
        if !unidades_distintas_de_cero(*unidades) {
            continue;
        }
        if let Some(clave) = por_nombre.get(&normalizar(descripcion)) {
            resultado.entry((*clave).to_string()).or_default().insert(servidor.clone());
        }
    }
    resultado
}

#[cfg(test)]
mod pruebas_de_lotes {
    use super::*;

    fn lista(pares: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        pares
            .iter()
            .map(|(nombre, claves)| (nombre.to_string(), claves.iter().map(|c| c.to_string()).collect()))
            .collect()
    }

    #[test]
    fn cada_ronda_lleva_una_clave_por_nombre() {
        let por_nombre = lista(&[("a", &["c1", "c2", "c3"]), ("b", &["c4"])]);
        let lotes = lotes_de_verificacion(&por_nombre, 10);
        assert_eq!(lotes.len(), 3);
        assert_eq!(lotes[0], vec![("c1".to_string(), "a".to_string()), ("c4".to_string(), "b".to_string())]);
        assert_eq!(lotes[1], vec![("c2".to_string(), "a".to_string())]);
        assert_eq!(lotes[2], vec![("c3".to_string(), "a".to_string())]);
        // Ningún lote repite un nombre.
        for lote in &lotes {
            let nombres: BTreeSet<&str> = lote.iter().map(|(_, n)| n.as_str()).collect();
            assert_eq!(nombres.len(), lote.len());
        }
    }

    #[test]
    fn un_lote_no_pasa_de_su_tamano() {
        let por_nombre = lista(&[("a", &["c1"]), ("b", &["c2"]), ("c", &["c3"])]);
        let lotes = lotes_de_verificacion(&por_nombre, 2);
        assert_eq!(lotes.len(), 2);
        assert!(lotes.iter().all(|l| l.len() <= 2));
    }

    #[test]
    fn sin_nombres_no_hay_lotes() {
        assert!(lotes_de_verificacion(&BTreeMap::new(), 10).is_empty());
    }

    #[test]
    fn cada_fila_se_atribuye_a_la_clave_de_su_nombre() {
        let lote = vec![("c1".to_string(), "a".to_string()), ("c4".to_string(), "b".to_string())];
        let filas = vec![
            (Some("S1".to_string()), Some("A".to_string()), 5.0),
            (Some("S2".to_string()), Some("A".to_string()), 0.0),
            (Some("S3".to_string()), Some("b".to_string()), -2.0),
            (None, Some("a".to_string()), 1.0),
        ];
        let servidores = servidores_de_lote(&filas, &lote);
        assert_eq!(servidores["c1"], BTreeSet::from(["S1".to_string()]));
        assert_eq!(servidores["c4"], BTreeSet::from(["S3".to_string()]));
    }

    #[test]
    fn una_clave_sin_filas_queda_vacia() {
        let lote = vec![("c9".to_string(), "z".to_string())];
        let servidores = servidores_de_lote(&[], &lote);
        assert!(servidores["c9"].is_empty());
    }
}

/// Los servidores donde vendió cada clave de un lote, a partir de filas con la dimensión de tipo de venta (servidor,
/// descripción del cliente, tipo, unidades). Con `tipos` (descripciones de tipo permitidas) solo cuentan las filas de
/// esos tipos; sin él, todas. Las unidades de cada (servidor, clave) se suman antes de mirar si son distintas de cero,
/// igual que Artus al agrupar: así una sola consulta sirve a una vista con filtro de tipo y a otra sin él.
pub fn servidores_de_lote_con_tipo(
    filas: &[(Option<String>, Option<String>, Option<String>, f64)],
    lote: &[(String, String)],
    tipos: Option<&BTreeSet<String>>,
) -> BTreeMap<String, BTreeSet<String>> {
    let por_nombre: BTreeMap<String, &str> = lote.iter().map(|(clave, nombre)| (normalizar(nombre), clave.as_str())).collect();
    let mut resultado: BTreeMap<String, BTreeSet<String>> =
        lote.iter().map(|(clave, _)| (clave.clone(), BTreeSet::new())).collect();
    let mut sumas: BTreeMap<(String, String), f64> = BTreeMap::new();
    for (servidor, descripcion, tipo, unidades) in filas {
        let (Some(servidor), Some(descripcion)) = (servidor, descripcion) else {
            continue;
        };
        if let Some(permitidos) = tipos {
            let Some(tipo) = tipo else {
                continue;
            };
            if !permitidos.contains(&normalizar(tipo)) {
                continue;
            }
        }
        if let Some(clave) = por_nombre.get(&normalizar(descripcion)) {
            *sumas.entry((servidor.clone(), (*clave).to_string())).or_insert(0.0) += unidades;
        }
    }
    for ((servidor, clave), suma) in sumas {
        if unidades_distintas_de_cero(suma) {
            resultado.entry(clave).or_default().insert(servidor);
        }
    }
    resultado
}

#[cfg(test)]
mod pruebas_de_tipo {
    use super::*;

    #[test]
    fn la_vista_con_tipo_solo_suma_sus_tipos_y_la_otra_suma_todo() {
        let lote = vec![("c1".to_string(), "a".to_string())];
        // S1: SERVICIO +5 y MOSTRADOR −5. Sin tipo suma 0 (no cuenta); con SERVICIO suma 5 (sí).
        // S2: solo MOSTRADOR +3. Sin tipo cuenta; con SERVICIO no.
        let filas = vec![
            (Some("S1".to_string()), Some("A".to_string()), Some("SERVICIO".to_string()), 5.0),
            (Some("S1".to_string()), Some("A".to_string()), Some("MOSTRADOR".to_string()), -5.0),
            (Some("S2".to_string()), Some("A".to_string()), Some("MOSTRADOR".to_string()), 3.0),
        ];
        let tipos = BTreeSet::from(["SERVICIO".to_string()]);
        let con = servidores_de_lote_con_tipo(&filas, &lote, Some(&tipos));
        let sin = servidores_de_lote_con_tipo(&filas, &lote, None);
        assert_eq!(con["c1"], BTreeSet::from(["S1".to_string()]));
        assert_eq!(sin["c1"], BTreeSet::from(["S2".to_string()]));
    }

    #[test]
    fn una_fila_sin_tipo_no_cuenta_para_la_vista_con_tipo() {
        let lote = vec![("c1".to_string(), "a".to_string())];
        let filas = vec![(Some("S1".to_string()), Some("A".to_string()), None, 4.0)];
        let tipos = BTreeSet::from(["SERVICIO".to_string()]);
        assert!(servidores_de_lote_con_tipo(&filas, &lote, Some(&tipos))["c1"].is_empty());
        assert_eq!(servidores_de_lote_con_tipo(&filas, &lote, None)["c1"], BTreeSet::from(["S1".to_string()]));
    }
}

/// Resultado de asignar claves: las filas para la regla y los nombres que no se pudieron ubicar en el catálogo o en el servidor.
#[derive(Debug, Clone, Default)]
pub struct ClavesAsignadas {
    pub filas: Vec<FilaDeCliente>,
    pub sin_ubicar: Vec<String>,
}

/// La clave de cada cliente de cada servidor. Solo cuentan las claves que vendieron en ese servidor.
/// - Un nombre con una sola clave usa esa clave.
/// - Un nombre con varias claves usa las que vendieron en el servidor; si ninguna vendió ahí, no se le asigna a ese servidor.
/// - Un nombre «NA» con una clave con prefijo que vendió ahí pasa por su prefijo y queda marcado con advertencia.
/// - Un nombre que no está en el catálogo se avisa en `sin_ubicar`.
pub fn asignar_claves(
    clientes: &[ClienteDelMes],
    candidatas: &BTreeMap<String, Vec<String>>,
    servidores_de_clave: &BTreeMap<String, BTreeSet<String>>,
    formato: Formato,
) -> ClavesAsignadas {
    let mut asignadas = ClavesAsignadas::default();
    for cliente in clientes {
        let claves = claves_de(&cliente.descripcion, candidatas, formato);
        if claves.is_empty() {
            if !asignadas.sin_ubicar.contains(&cliente.descripcion) {
                asignadas.sin_ubicar.push(cliente.descripcion.clone());
            }
            continue;
        }
        let vendidas: Vec<String> = claves
            .into_iter()
            .filter(|clave| vendio_en(clave, &cliente.servidor, servidores_de_clave))
            .collect();
        if vendidas.is_empty() {
            if !asignadas.sin_ubicar.contains(&cliente.descripcion) {
                asignadas.sin_ubicar.push(cliente.descripcion.clone());
            }
            continue;
        }
        if es_nombre_na(&cliente.descripcion) {
            if let Some(clave) = vendidas.iter().find(|clave| clave_valida(clave, formato)) {
                asignadas.filas.push(FilaDeCliente {
                    servidor: Some(cliente.servidor.clone()),
                    clave: Some(clave.clone()),
                    advertencia: true,
                });
                continue;
            }
        }
        for clave in vendidas {
            asignadas.filas.push(FilaDeCliente {
                servidor: Some(cliente.servidor.clone()),
                clave: Some(clave),
                advertencia: false,
            });
        }
    }
    asignadas
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn cliente(servidor: &str, descripcion: &str) -> ClienteDelMes {
        ClienteDelMes {
            servidor: servidor.to_string(),
            descripcion: descripcion.to_string(),
        }
    }

    fn candidatas(pares: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        pares
            .iter()
            .map(|(nombre, claves)| (nombre.to_string(), claves.iter().map(|c| c.to_string()).collect()))
            .collect()
    }

    fn claves_de_filas(asignadas: &ClavesAsignadas, servidor: &str) -> Vec<String> {
        asignadas
            .filas
            .iter()
            .filter(|fila| fila.servidor.as_deref() == Some(servidor))
            .filter_map(|fila| fila.clave.clone())
            .collect()
    }

    #[test]
    fn normalizar_quita_comillas_espacios_y_mayusculas() {
        assert_eq!(normalizar("\"Wainer  Diego \""), "WAINER DIEGO");
        assert_eq!(normalizar("WAINER DIEGO"), "WAINER DIEGO");
    }

    #[test]
    fn los_clientes_del_mes_son_los_que_tienen_unidades_distintas_de_cero() {
        let filas = vec![
            (Some("A".to_string()), Some("UNO".to_string()), 1.0),
            (Some("A".to_string()), Some("UNO".to_string()), 2.0),
            (Some("A".to_string()), Some("DOS".to_string()), 0.0),
            (Some("B".to_string()), Some("UNO".to_string()), -1.0),
        ];

        let clientes = clientes_del_mes(&filas);

        let nombres: Vec<(&str, &str)> = clientes.iter().map(|c| (c.servidor.as_str(), c.descripcion.as_str())).collect();
        // DOS tiene unidades 0: no es cliente del mes. UNO aparece una sola vez por servidor.
        assert_eq!(nombres, vec![("A", "UNO"), ("B", "UNO")]);
    }

    #[test]
    fn no_se_suma_ni_se_resta_un_registro_distinto_de_cero_basta() {
        // +1 y −1 son dos registros distintos de cero: el cliente cuenta aunque la suma sea 0.
        let filas = vec![
            (Some("A".to_string()), Some("TRES".to_string()), 1.0),
            (Some("A".to_string()), Some("TRES".to_string()), -1.0),
            (Some("A".to_string()), Some("CUATRO".to_string()), 0.0),
            (Some("A".to_string()), Some("CUATRO".to_string()), 0.0),
        ];

        let clientes = clientes_del_mes(&filas);

        let nombres: Vec<&str> = clientes.iter().map(|c| c.descripcion.as_str()).collect();
        assert_eq!(nombres, vec!["TRES"]);
    }

    #[test]
    fn unidades_distintas_de_cero_incluye_negativas() {
        assert!(unidades_distintas_de_cero(1.0));
        assert!(unidades_distintas_de_cero(-1.0));
        assert!(!unidades_distintas_de_cero(0.0));
    }

    #[test]
    fn las_claves_del_catalogo_se_buscan_por_nombre_exacto() {
        let miembros = vec![
            ("S09-HYP-131910".to_string(), "\"ADMINISTRACION DE PROYECTOS APSA\"".to_string()),
            ("S09-HYP-26143".to_string(), "\"ADMINISTRACION DE PROYECTOS APSA\"".to_string()),
            ("S1-9".to_string(), "ADMINISTRACION DE PROYECTOS APSA SA".to_string()),
        ];

        assert_eq!(
            claves_con_la_descripcion(&miembros, "ADMINISTRACION DE PROYECTOS APSA"),
            vec!["S09-HYP-131910".to_string(), "S09-HYP-26143".to_string()]
        );
    }

    #[test]
    fn un_nombre_con_clave_con_prefijo_usa_esa_clave() {
        let clientes = vec![cliente("BYD Interlomas", "CAMARGO DE LA PEÑA PABLO")];
        let asignadas = asignar_claves(
            &clientes,
            &candidatas(&[("CAMARGO DE LA PEÑA PABLO", &["BDI-107426"])]),
            &BTreeMap::new(),
            Formato::AlInicio,
        );

        assert_eq!(claves_de_filas(&asignadas, "BYD Interlomas"), vec!["BDI-107426".to_string()]);
        assert!(asignadas.sin_ubicar.is_empty());
    }

    #[test]
    fn la_clave_sin_cliente_cuenta_como_sin_prefijo() {
        // «*NA» es una clave mal homologada: sin prefijo, así que el servidor la cuenta.
        let clientes = vec![cliente("BYD Interlomas", "*NA")];

        let asignadas = asignar_claves(&clientes, &BTreeMap::new(), &BTreeMap::new(), Formato::AlInicio);

        assert_eq!(claves_de_filas(&asignadas, "BYD Interlomas"), vec!["*NA".to_string()]);
        assert!(!asignadas.filas[0].advertencia);
    }

    #[test]
    fn un_cliente_llamado_na_con_clave_con_prefijo_pasa_por_su_prefijo() {
        // «GWT-NA» con cliente «NA»: cumple con el prefijo. El «*NA» del catálogo no cuenta.
        let clientes = vec![cliente("Hyundai Metepec", "NA")];
        let por_nombre = candidatas(&[("NA", &["*NA", "GWT-NA"])]);

        let asignadas = asignar_claves(&clientes, &por_nombre, &BTreeMap::new(), Formato::AlInicio);

        assert_eq!(claves_de_filas(&asignadas, "Hyundai Metepec"), vec!["GWT-NA".to_string()]);
        assert!(asignadas.filas[0].advertencia, "el nombre NA queda marcado como mal homologado");
    }

    #[test]
    fn un_nombre_solo_con_claves_sin_prefijo_falla_con_todas() {
        let clientes = vec![cliente("A", "FILSI ARRENDADORA")];

        let asignadas = asignar_claves(
            &clientes,
            &candidatas(&[("FILSI ARRENDADORA", &["12345", "67890"])]),
            &BTreeMap::new(),
            Formato::AlInicio,
        );

        // Todas las claves son inválidas: da igual cuál vendió, se usa la representativa y el cliente falla igual.
        assert_eq!(claves_de_filas(&asignadas, "A"), vec!["12345".to_string()]);
        assert!(asignadas.sin_ubicar.is_empty());
    }

    #[test]
    fn un_nombre_con_clave_buena_y_mala_solo_culpa_al_servidor_donde_vendio_la_mala() {
        // Mismo cliente con «343945» (sin prefijo) y «S03-TOS-343945» (con prefijo).
        let clientes = vec![
            cliente("A", "CENTRO RENACE"),
            cliente("B", "CENTRO RENACE"),
        ];
        let por_nombre = candidatas(&[("CENTRO RENACE", &["343945", "S03-TOS-343945"])]);
        let mut servidores: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        servidores.insert("343945".to_string(), BTreeSet::from(["A".to_string()]));
        servidores.insert("S03-TOS-343945".to_string(), BTreeSet::from(["B".to_string()]));

        let asignadas = asignar_claves(&clientes, &por_nombre, &servidores, Formato::AlInicio);

        assert_eq!(claves_de_filas(&asignadas, "A"), vec!["343945".to_string()]);
        assert_eq!(claves_de_filas(&asignadas, "B"), vec!["S03-TOS-343945".to_string()]);
        assert_eq!(
            claves_por_verificar(&clientes, &por_nombre, Formato::AlInicio),
            BTreeSet::from(["343945".to_string(), "S03-TOS-343945".to_string()])
        );
    }

    #[test]
    fn un_nombre_con_todas_sus_claves_iguales_no_gasta_verificacion() {
        // Si todas las claves del nombre cumplen (o ninguna cumple), no hace falta saber cuál vendió en cada
        // servidor: se colapsan a una representativa y no se pide verificación.
        let clientes = vec![cliente("A", "XK MEDIA S.A. DE C.V."), cliente("B", "XK MEDIA S.A. DE C.V.")];
        let solo_malas = candidatas(&[("XK MEDIA S.A. DE C.V.", &["3848", "38660", "39238"])]);
        assert!(claves_por_verificar(&clientes, &solo_malas, Formato::AlInicio).is_empty());
        let asignadas = asignar_claves(&clientes, &solo_malas, &BTreeMap::new(), Formato::AlInicio);
        assert_eq!(claves_de_filas(&asignadas, "A"), vec!["3848".to_string()]);
        assert_eq!(claves_de_filas(&asignadas, "B"), vec!["3848".to_string()]);

        let solo_buenas = candidatas(&[("XK MEDIA S.A. DE C.V.", &["SA1-3848", "S2-38660", "PS-9"])]);
        assert!(claves_por_verificar(&clientes, &solo_buenas, Formato::AlInicio).is_empty());
        let asignadas = asignar_claves(&clientes, &solo_buenas, &BTreeMap::new(), Formato::AlInicio);
        assert_eq!(claves_de_filas(&asignadas, "A"), vec!["SA1-3848".to_string()]);
        assert!(asignadas.sin_ubicar.is_empty());
    }

    #[test]
    fn un_nombre_que_no_esta_en_el_catalogo_se_avisa_y_no_se_evalua() {
        let clientes = vec![cliente("A", "NOMBRE RARO"), cliente("B", "NOMBRE RARO")];

        let asignadas = asignar_claves(&clientes, &BTreeMap::new(), &BTreeMap::new(), Formato::AlInicio);

        assert!(asignadas.filas.is_empty());
        assert_eq!(asignadas.sin_ubicar, vec!["NOMBRE RARO".to_string()]);
    }

    #[test]
    fn el_registro_na_con_prefijo_conserva_su_clave() {
        let clientes = vec![cliente("BMW Interlomas", "NA")];

        let asignadas = asignar_claves(
            &clientes,
            &candidatas(&[("NA", &["S15-NA"])]),
            &BTreeMap::new(),
            Formato::AlInicio,
        );

        assert_eq!(claves_de_filas(&asignadas, "BMW Interlomas"), vec!["S15-NA".to_string()]);
    }

    #[test]
    fn un_nombre_con_varias_claves_usa_la_que_vendio_en_ese_servidor() {
        // «RIVERA» tiene una clave buena en Hyundai Interlomas y una sin prefijo en Hyundai Santa Fe: como discrepan
        // en validez, se verifica cuál vendió en cada servidor y en Santa Fe solo cuenta la suya.
        let clientes = vec![cliente("Hyundai Santa Fe", "RIVERA")];
        let por_nombre = candidatas(&[("RIVERA", &["HYI-3705", "133737"])]);
        let mut servidores: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        servidores.insert("HYI-3705".to_string(), BTreeSet::from(["Hyundai Interlomas".to_string()]));
        servidores.insert("133737".to_string(), BTreeSet::from(["Hyundai Santa Fe".to_string()]));

        let asignadas = asignar_claves(&clientes, &por_nombre, &servidores, Formato::AlInicio);

        assert_eq!(claves_de_filas(&asignadas, "Hyundai Santa Fe"), vec!["133737".to_string()]);
        assert_eq!(
            claves_por_verificar(&clientes, &por_nombre, Formato::AlInicio),
            BTreeSet::from(["HYI-3705".to_string(), "133737".to_string()])
        );
    }

    #[test]
    fn un_nombre_cuyas_claves_no_vendieron_en_ese_servidor_no_se_asigna_ahi() {
        // Claves que discrepan en validez (una con prefijo y otra sin él): se verifica y ninguna vendió en Santa Fe.
        let clientes = vec![cliente("Hyundai Santa Fe", "RIVERA")];
        let por_nombre = candidatas(&[("RIVERA", &["HYI-3705", "999"])]);
        let mut servidores: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        servidores.insert("HYI-3705".to_string(), BTreeSet::from(["Hyundai Interlomas".to_string()]));
        servidores.insert("999".to_string(), BTreeSet::from(["Hyundai Interlomas".to_string()]));

        let asignadas = asignar_claves(&clientes, &por_nombre, &servidores, Formato::AlInicio);

        assert!(asignadas.filas.is_empty());
        assert_eq!(asignadas.sin_ubicar, vec!["RIVERA".to_string()]);
    }
}
