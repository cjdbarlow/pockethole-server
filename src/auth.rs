// Libraries

// function to generate long-lived device token
pub fn generate_device_token() -> String {
    // 32 bytes is 64 hex characters
    let mut bytes = [0u8; 32];

    getrandom::fill(&mut bytes)
    .expect("Operating system random generator failed when generating device token.");

    hex::encode(bytes)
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
}