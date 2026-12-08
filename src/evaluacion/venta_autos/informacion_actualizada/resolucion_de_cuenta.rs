//! Resolución del identificador del `.env` a la cuenta del backend.
//!
//! Única responsabilidad: emparejar nombres (`CHEVRIO` → `Chev del Rio`,
//! `TERSA` → `GRUPO Tersa`). No consulta la red ni califica nada.

/// Resuelve la cuenta del backend que corresponde al identificador del `.env`.
/// Compara sin mayúsculas, acentos ni signos; acepta coincidencia exacta, que
/// uno contenga al otro (mínimo 5 caracteres) o una distancia de edición de 3
/// como máximo.
pub(crate) fn resolver_cuenta_del_backend(identificador: &str, cuentas: &[String]) -> Option<String> {
    let buscada = normalizar_para_comparar(identificador);
    if buscada.is_empty() {
        return None;
    }

    if let Some(exacta) = cuentas
        .iter()
        .find(|cuenta| normalizar_para_comparar(cuenta) == buscada)
    {
        return Some(exacta.clone());
    }

    let mut mejor: Option<(usize, usize, &String)> = None;
    for cuenta in cuentas {
        let normalizada = normalizar_para_comparar(cuenta);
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
        match mejor {
            None => mejor = Some((candidata, longitud, cuenta)),
            Some((mejor_distancia, mejor_longitud, _)) => {
                if candidata < mejor_distancia
                    || (candidata == mejor_distancia && longitud > mejor_longitud)
                {
                    mejor = Some((candidata, longitud, cuenta));
                }
            }
        }
    }

    mejor.map(|(_, _, cuenta)| cuenta.clone())
}

fn normalizar_para_comparar(texto: &str) -> String {
    texto
        .chars()
        .filter_map(|caracter| match caracter {
            'a'..='z' | 'A'..='Z' | '0'..='9' => Some(caracter.to_ascii_uppercase()),
            'á' | 'Á' => Some('A'),
            'é' | 'É' => Some('E'),
            'í' | 'Í' => Some('I'),
            'ó' | 'Ó' => Some('O'),
            'ú' | 'Ú' | 'ü' | 'Ü' => Some('U'),
            'ñ' | 'Ñ' => Some('N'),
            _ => None,
        })
        .collect()
}

fn distancia_de_edicion(izquierda: &str, derecha: &str) -> usize {
    let izquierda: Vec<char> = izquierda.chars().collect();
    let derecha: Vec<char> = derecha.chars().collect();

    let mut anterior: Vec<usize> = (0..=derecha.len()).collect();
    let mut actual = vec![0usize; derecha.len() + 1];

    for (indice_izquierda, caracter_izquierda) in izquierda.iter().enumerate() {
        actual[0] = indice_izquierda + 1;
        for (indice_derecha, caracter_derecha) in derecha.iter().enumerate() {
            let costo = usize::from(caracter_izquierda != caracter_derecha);
            let borrar = anterior[indice_derecha + 1] + 1;
            let insertar = actual[indice_derecha] + 1;
            let sustituir = anterior[indice_derecha] + costo;
            actual[indice_derecha + 1] = borrar.min(insertar).min(sustituir);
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
    fn encuentra_la_cuenta_por_coincidencia_exacta() {
        let disponibles = cuentas(&["Autosur", "Cajeme", "acasa"]);
        assert_eq!(
            resolver_cuenta_del_backend("AUTOSUR", &disponibles),
            Some("Autosur".to_string())
        );
        assert_eq!(
            resolver_cuenta_del_backend("ACASA", &disponibles),
            Some("acasa".to_string())
        );
    }

    #[test]
    fn resuelve_las_cuentas_que_no_coinciden_al_pie_de_la_letra() {
        let disponibles = cuentas(&[
            "Carmen Motors",
            "Chev del Rio",
            "GRUPO Tersa",
            "Plasencia II",
            "Grupo M",
            "HONDA TEC",
        ]);
        assert_eq!(
            resolver_cuenta_del_backend("CARMEN", &disponibles),
            Some("Carmen Motors".to_string())
        );
        assert_eq!(
            resolver_cuenta_del_backend("CHEVRIO", &disponibles),
            Some("Chev del Rio".to_string())
        );
        assert_eq!(
            resolver_cuenta_del_backend("TERSA", &disponibles),
            Some("GRUPO Tersa".to_string())
        );
        assert_eq!(
            resolver_cuenta_del_backend("PLASCENCIA_II", &disponibles),
            Some("Plasencia II".to_string())
        );
        assert_eq!(
            resolver_cuenta_del_backend("GRUPO_M", &disponibles),
            Some("Grupo M".to_string())
        );
        assert_eq!(
            resolver_cuenta_del_backend("HONDA_TEC", &disponibles),
            Some("HONDA TEC".to_string())
        );
    }

    #[test]
    fn no_inventa_una_cuenta_que_no_existe() {
        let disponibles = cuentas(&["Autosur", "Cajeme"]);
        assert_eq!(resolver_cuenta_del_backend("ZIGA", &disponibles), None);
    }
}
