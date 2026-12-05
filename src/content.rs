//Libraries

// Determine file type
// - UTF-8 will be stored in sqlite, and can have merge conflicts resolved
// - All others files will be stored in data/attachments 
#[derive(Debug, PartialEq)]
pub enum Content {
    Utf8(String),
    Binary(Vec<u8>),
}

pub fn classify_file(bytes: &[u8]) -> Content {
    // file content as utf8
    let as_utf8: Result<&str, std::str::Utf8Error> = std::str::from_utf8(bytes);

    // success modes
    let is_no_zero_bytes = !bytes.contains(&0);
    let is_utf8 = as_utf8.is_ok();

    // If the file is valid UTF8 and does not have zero bytes, then:
    // - convert windows line endings to linux for consistency
    // - treat it as text
    // - return that as a string to Content
    if is_utf8 && is_no_zero_bytes {
        return Content::Utf8(as_utf8.unwrap().replace("\r\n", "\n"));

    // Otherwise, return the bytes as binary
    } else {
        return Content::Binary(bytes.to_vec());
    }
}

// Tests
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_unix_text_is_text() {
        assert_eq!(
            classify_file(b"* TODO Buy milk\n"),
            Content::Utf8(String::from("* TODO Buy milk\n"))
        );
    }

    #[test]
    fn test_windows_text_is_text() {
        assert_eq!(
            classify_file(b"one\r\ntwo\r\n"),
            Content::Utf8(String::from("one\ntwo\n"))
        );
    }

    #[test]
    fn test_mixed_line_endings_is_text() {
        assert_eq!(
            classify_file(b"one\r\ntwo\n"),
            Content::Utf8(String::from("one\ntwo\n"))
        );
    }

    #[test]
    fn test_not_utf8_is_not_text() {
        assert_eq!(
            // Latin-1 é is not a valid utf-8 character
            classify_file(b"caf\xe9"),
            // same bytes
            Content::Binary(vec![99, 97, 102, 233])
        );
    }

    #[test]
    fn test_empty_file_is_text() {
        assert_eq!(
            classify_file(b""),
            Content::Utf8(String::from(""))
        );
    }

    #[test]
    fn test_file_containing_byte_zeros_is_binary() {
        assert_eq!(
            classify_file(b"h\0i\0"),
            Content::Binary(vec![104, 0, 105, 0])
        );
    }


}