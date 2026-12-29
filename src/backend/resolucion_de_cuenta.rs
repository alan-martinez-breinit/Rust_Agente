//! Empareja el identificador del cliente (`.env`, p. ej. `CHEVRIO`) con la cuenta
//! del backend (p. ej. `Chev del Rio`). Primero mira la tabla de excepciones; si no
//! está ahí, compara sin mayúsculas, acentos ni signos: coincidencia exacta, o una
//! contención (mínimo 5 caracteres), o distancia de edición de 3 como máximo.

use super::normalizar;

/// Clientes que no se pueden emparejar por parecido (identificador normalizado → cuenta del backend). `PLASCENCIA_I` queda
/// igual de cerca de «Plasencia» que de «Plasencia II», y mandarlo a la segunda mezclaba los dos clientes en el monitor.
const CUENTA_POR_CLIENTE: [(&str, &str); 2] = [("PLASCENCIAI", "Plasencia"), ("PLASCENCIAII", "Plasencia II")];

/// Cuenta del backend que corresponde al identificador, o `None`.
pub fn resolver_cuenta_del_backend(identificador: &str, cuentas: &[String]) -> Option<String> {
    let buscada = normalizar(identificador);
    if buscada.is_empty() {
        return None;
    }

    // Lo de la tabla no se adivina: si su cuenta no está en el backend, no hay cuenta.
    let excepcion = CUENTA_POR_CLIENTE.iter().find(|(cliente, _)| *cliente == buscada);
    let exacta = excepcion.map_or_else(|| buscada.clone(), |(_, cuenta)| normalizar(cuenta));
    if let Some(cuenta) = cuentas.iter().find(|cuenta| normalizar(cuenta) == exacta) {
        return Some(cuenta.clone());
    }
    if excepcion.is_some() {
        return None;
    }

    // (distancia, largo del nombre, cuenta) de cada cuenta que se parece; una contención cuenta como distancia 0.
    let parecidas: Vec<(usize, usize, &String)> = cuentas
        .iter()
        .filter_map(|cuenta| {
            let normalizada = normalizar(cuenta);
            if normalizada.is_empty() {
                return None;
            }
            let se_contienen = buscada.len() >= 5
                && (normalizada.contains(&buscada) || buscada.contains(&normalizada));
            let distancia = if se_contienen { 0 } else { distancia_de_edicion(&buscada, &normalizada) };
            (distancia <= 3).then_some((distancia, normalizada.len(), cuenta))
        })
        .collect();
    let menor = parecidas.iter().map(|(distancia, _, _)| *distancia).min()?;
    let mejores: Vec<_> = parecidas.into_iter().filter(|(distancia, _, _)| *distancia == menor).collect();
    // Dos nombres igual de parecidos: elegir uno mandaría las evaluaciones a otro cliente.
    if menor > 0 && mejores.len() > 1 {
        return None;
    }

    mejores.into_iter().max_by_key(|(_, largo, _)| *largo).map(|(_, _, cuenta)| cuenta.clone())
}

fn distancia_de_edicion(izquierda: &str, derecha: &str) -> usize {
    let izquierda: Vec<char> = izquierda.chars().collect();
    let derecha: Vec<char> = derecha.chars().collect();

    let mut anterior: Vec<usize> = (0..=derecha.len()).collect();
    let mut actual = vec![0usize; derecha.len() + 1];

    for (i, caracter_izquierda) in izquierda.iter().enumerate() {
        actual[0] = i + 1;
        for (j, caracter_derecha) in derecha.iter().enumerate() {
            let costo = usize::from(caracter_izquierda != caracter_derecha);
            let borrar = anterior[j + 1] + 1;
            let insertar = actual[j] + 1;
            let sustituir = anterior[j] + costo;
            actual[j + 1] = borrar.min(insertar).min(sustituir);
        }
        std::mem::swap(&mut anterior, &mut actual);
    }

    anterior[derecha.len()]
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn cuentas(nombres: &[&str]) -> Vec<String> {
        nombres.iter().map(|nombre| nombre.to_string()).collect()
    }

    #[test]
    fn coincidencia_exacta() {
        let disponibles = cuentas(&["Autosur", "Cajeme", "acasa"]);
        assert_eq!(resolver_cuenta_del_backend("AUTOSUR", &disponibles), Some("Autosur".into()));
        assert_eq!(resolver_cuenta_del_backend("ACASA", &disponibles), Some("acasa".into()));
    }

    #[test]
    fn resuelve_nombres_que_no_coinciden_al_pie_de_la_letra() {
        let disponibles = cuentas(&["Carmen Motors", "Chev del Rio", "GRUPO Tersa", "Plasencia II", "Grupo M", "HONDA TEC"]);
        assert_eq!(resolver_cuenta_del_backend("CARMEN", &disponibles), Some("Carmen Motors".into()));
        assert_eq!(resolver_cuenta_del_backend("CHEVRIO", &disponibles), Some("Chev del Rio".into()));
        assert_eq!(resolver_cuenta_del_backend("TERSA", &disponibles), Some("GRUPO Tersa".into()));
        assert_eq!(resolver_cuenta_del_backend("PLASCENCIA_II", &disponibles), Some("Plasencia II".into()));
        assert_eq!(resolver_cuenta_del_backend("GRUPO_M", &disponibles), Some("Grupo M".into()));
        assert_eq!(resolver_cuenta_del_backend("HONDA_TEC", &disponibles), Some("HONDA TEC".into()));
    }

    #[test]
    fn no_inventa_una_cuenta_que_no_existe() {
        let disponibles = cuentas(&["Autosur", "Cajeme"]);
        assert_eq!(resolver_cuenta_del_backend("ZIGA", &disponibles), None);
    }

    #[test]
    fn cada_plasencia_va_a_su_cuenta() {
        let disponibles = cuentas(&["Plasencia II", "Plasencia"]);
        assert_eq!(resolver_cuenta_del_backend("PLASCENCIA_I", &disponibles), Some("Plasencia".into()));
        assert_eq!(resolver_cuenta_del_backend("PLASCENCIA_II", &disponibles), Some("Plasencia II".into()));
    }

    #[test]
    fn plasencia_i_no_cae_en_plasencia_ii_si_falta_su_cuenta() {
        let disponibles = cuentas(&["Plasencia II"]);
        assert_eq!(resolver_cuenta_del_backend("PLASCENCIA_I", &disponibles), None);
    }

    #[test]
    fn los_clientes_del_env_caen_cada_uno_en_su_cuenta() {
        const PARES: [(&str, &str); 36] = [
            ("ACASA", "Acasa"), ("ADC", "ADC"), ("AUTOPOLIS", "Autopolis"), ("AUTOSUR", "Autosur"), ("BOURS", "Bours"),
            ("BRAVO", "Bravo"), ("CAJEME", "Cajeme"), ("CAMPECHANA", "Campechana"), ("CARMEN", "Carmen Motors"),
            ("CESLO", "CESLO"), ("CHARUR", "Charur"), ("CHESA", "CHESA"), ("CHEVRIO", "Chev del Rio"),
            ("CONTINENTAL", "Continental"), ("CR3", "CR3"), ("DIFRENOSA", "Difrenosa"), ("FAME", "FAME"), ("GASME", "GASME"),
            ("GOCAR", "GOCAR"), ("GPA", "GPA"), ("GRUPO_CAR", "Grupo CAR"), ("GRUPO_M", "Grupo M"),
            ("GRUPO_RIO", "Grupo Rio"), ("HONDA_TEC", "HONDA TEC"), ("HUERPEL", "Huerpel"), ("PEREGRINA", "PEREGRINA"),
            ("PLASCENCIA_I", "Plasencia"), ("PLASCENCIA_II", "Plasencia II"), ("REFRAN", "Refran"), ("SONI", "Soni"),
            ("SUNROAD", "Sunroad"), ("TERSA", "GRUPO Tersa"), ("VANGUARDIA", "Vanguardia"), ("ZAMA", "ZAMA"),
            ("ZIGA", "ZIGA"), ("ZMOTORS", "Zmotors"),
        ];
        let disponibles: Vec<String> = PARES.iter().map(|(_, cuenta)| cuenta.to_string()).collect();
        for (cliente, cuenta) in PARES {
            assert_eq!(resolver_cuenta_del_backend(cliente, &disponibles).as_deref(), Some(cuenta), "{cliente}");
        }
    }

    #[test]
    fn un_empate_por_parecido_no_elige_cuenta() {
        let disponibles = cuentas(&["Zama", "Ziga"]);
        assert_eq!(resolver_cuenta_del_backend("ZIMA", &disponibles), None);
    }
}
