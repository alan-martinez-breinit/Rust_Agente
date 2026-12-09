//! Empareja el identificador del cliente (`.env`, p. ej. `CHEVRIO`) con la cuenta
//! del backend (p. ej. `Chev del Rio`). Compara sin mayúsculas, acentos ni signos:
//! coincidencia exacta, o una contención (mínimo 5 caracteres), o distancia de
//! edición de 3 como máximo.

use super::normalizar;

/// Cuenta del backend que corresponde al identificador, o `None`.
pub fn resolver_cuenta_del_backend(identificador: &str, cuentas: &[String]) -> Option<String> {
    let buscada = normalizar(identificador);
    if buscada.is_empty() {
        return None;
    }

    if let Some(exacta) = cuentas.iter().find(|cuenta| normalizar(cuenta) == buscada) {
        return Some(exacta.clone());
    }

    let mut mejor: Option<(usize, usize, &String)> = None;
    for cuenta in cuentas {
        let normalizada = normalizar(cuenta);
        if normalizada.is_empty() {
            continue;
        }
        let se_contienen = buscada.len() >= 5
            && (normalizada.contains(&buscada) || buscada.contains(&normalizada));
        let distancia = distancia_de_edicion(&buscada, &normalizada);
        let candidata = if se_contienen {
            0
        } else if distancia <= 3 {
            distancia
        } else {
            continue;
        };

        let longitud = normalizada.len();
        let gana = match mejor {
            None => true,
            Some((mejor_distancia, mejor_longitud, _)) => {
                candidata < mejor_distancia
                    || (candidata == mejor_distancia && longitud > mejor_longitud)
            }
        };
        if gana {
            mejor = Some((candidata, longitud, cuenta));
        }
    }

    mejor.map(|(_, _, cuenta)| cuenta.clone())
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
}
