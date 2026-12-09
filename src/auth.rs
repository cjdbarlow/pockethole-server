// Libraries

// Constants
//// letters that a pairing code can be generated from (RFC 8628 section 6.1)
const PAIRING_ALPHABET: &[u8] = b"BCDFGHJKLMNPQRSTVWXZ";

// function to generate long-lived device token
pub fn generate_device_token() -> String {
    // placeholder. 32 bytes is 64 hex characters
    let mut bytes = [0u8; 32];

    getrandom::fill(&mut bytes)
    .expect("Operating system random generator failed when generating device token.");

    hex::encode(bytes)
}

pub fn generate_pairing_code() -> String {
    let mut code = String::new();

    for position in 0..12 {
        // dashes in 4 and 8 to create 3 blocks of 4 characters
        // the usual character placement still runs after so we loop 12 times
        // ... loops 4 and 8 add 2 characters to the string
        if position == 4 || position == 8 {
            code.push('-');
        }

        // generate a random number and divide by the length of the alphabet
        // to get the position in the pairing alphabet for that letter
        let random_number = getrandom::u32()
            .expect("Operating system random generator failed when generating pairing code.");
        
        let letter = PAIRING_ALPHABET[(random_number % 20) as usize];
        // add to the string
        code.push(letter as char);
    }
    
    // return the finished code
    code
}

// function to standardise the formatting of a pairing code so that all versions will get the same hash
pub fn standardise_pairing_code(code: &str) -> String {
    // take code, filter out hypens and spaces, and then return it in full caps
    code
    .chars()
    .filter(|c| *c != '-')
    .filter(|c| *c != ' ')
    .collect::<String>()
    .to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_token_is_64_chars_of_hexademical() {
        // check lenght is correct
        assert_eq!(generate_device_token().len(), 64);
        // check format is correct
        assert!(generate_device_token().chars().all(|c| c.is_ascii_hexdigit()))
     }

    #[test]
    fn test_tokens_are_unique() {
        // generate a 100 tokens and keep only the unique ones
        let tokens: std::collections::HashSet<String> =
            (0..100)
            .map(|_| generate_device_token())
            .collect();

        // check there are 100 of them
        assert_eq!(tokens.len(), 100);
     }

     #[test]
     fn test_pairing_code_has_correct_format() {
        // check length is correct
        assert_eq!(generate_pairing_code().len(), 14);

        // check letters are all from alphabet
        let test_alphabet = std::str::from_utf8(PAIRING_ALPHABET).unwrap();

        assert!(generate_pairing_code().chars()
            .filter(|c| *c != '-')
            .all(|c| test_alphabet.contains(c)));

        // check dashes are in correct position
        assert_eq!(generate_pairing_code().chars().nth(4), Some('-'));
        assert_eq!(generate_pairing_code().chars().nth(9), Some('-'));
     }

    #[test]
    fn test_pairing_codes_are_unique() {
        // generate a 100 codes and keep only the unique ones
        let codes: std::collections::HashSet<String> =
            (0..100)
            .map(|_| generate_pairing_code())
            .collect();

        // check there are 100 of them
        assert_eq!(codes.len(), 100);
     }

    #[test]
    fn test_pairing_codes_have_correct_length () {
        let code = generate_pairing_code();

        assert_eq!(standardise_pairing_code(&code).len(), 12);
    }

    #[test]
    fn test_pairing_code_works_with_hyphens () {
        let code_out = "KQMTBXDFPLRW";

        assert_eq!(standardise_pairing_code("kqmt-bxdf-plrw"), code_out);
    }

    #[test]
    fn test_pairing_code_works_with_spaces () {
        let code_out = "KQMTBXDFPLRW";

        assert_eq!(standardise_pairing_code("kqmt bxdf plrw"), code_out);
    }

    #[test]
    fn test_pairing_code_works_with_wack_capitalisation () {
        let code_out = "KQMTBXDFPLRW";

        assert_eq!(standardise_pairing_code("KQMt bXDf plrW"), code_out);
    }
}