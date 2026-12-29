use anyhow::{Result, bail};
use rand::Rng;

const LETTERS_WITHOUT_LOOKALIKES: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const LENGTH: usize = 16;
const GROUP: usize = 4;

pub fn new_code() -> String {
    let mut rng = rand::rng();
    let mut code = String::new();
    for position in 0..LENGTH {
        if position > 0 && position % GROUP == 0 {
            code.push('-');
        }
        let letter = rng.random_range(0..LETTERS_WITHOUT_LOOKALIKES.len());
        code.push(LETTERS_WITHOUT_LOOKALIKES[letter] as char);
    }
    code
}

pub fn parse_code(text: &str) -> Result<String> {
    let code: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let is_valid = code.len() == LENGTH
        && code
            .bytes()
            .all(|letter| LETTERS_WITHOUT_LOOKALIKES.contains(&letter));
    if !is_valid {
        bail!("Código inválido. Copie o código inteiro.");
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_round_trip() {
        let code = new_code();
        assert_eq!(code.len(), 19);
        let typed = format!(" {} ", code.to_lowercase());
        assert_eq!(parse_code(&typed).unwrap(), code.replace('-', ""));
    }

    #[test]
    fn rejects_invalid_codes() {
        for code in ["", "ABCD", "ABCD-ABCD-ABCD-ABC0", "ABCD-ABCD-ABCD-ABCÉ"] {
            assert!(parse_code(code).is_err(), "{code}");
        }
    }
}
