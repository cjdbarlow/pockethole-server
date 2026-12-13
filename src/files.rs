//Libraries
use std::collections::HashSet;
use sha2::{Digest};
use hex;

// Determine file type
// - UTF-8 will be stored in sqlite, and can have merge conflicts resolved
// - All others files will be stored in data/attachments 
#[derive(Debug, PartialEq)]
pub enum FileContent {
    Utf8(String),
    Binary(Vec<u8>),
}

// function to classify a file as utf8 or binary (other)
// utf8 files get stored in sqlite file_contents and can have merge conflicts resolved
// binary files get stored in data/attachments
pub fn classify_file(bytes: &[u8]) -> FileContent {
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
        return FileContent::Utf8(as_utf8.unwrap().replace("\r\n", "\n"));

    // Otherwise, return the bytes as binary
    } else {
        return FileContent::Binary(bytes.to_vec());
    }
}

// function to calculate a sha256 from a file and return it as a string
// files will get stored in a subdirectory named for the hash
pub fn hash_bytes(bytes: &[u8]) -> String {
    let hash = sha2::Sha256::digest(bytes);
    // return hash as a string
    // aside, this was interesting as a reason why this isn't done by default
    // https://news.ycombinator.com/item?id=21334799
    hex::encode(hash)
}

// function to save an attachment
// attachments are all files that are not utf8 encoded
// attachments saved as their sha256 hash (without an extension) in the attachments directory
// the actual file name (and type) are stored in the database
pub fn save_attachment(attachments_folder: &std::path::Path, file_bytes: &[u8]) -> std::io::Result<String> {
    // create attachment folder if it doesn't exist
    std::fs::create_dir_all(&attachments_folder)?;

    // get the name
    let hash = hash_bytes(file_bytes);
    let file_name = attachments_folder.join(&hash);

    // if the file already exists...
    // hash the existing file to make sure the contents are the same and there
    // wasn't an issue with saving
    if file_name.exists() {
        let existing_file_contents = std::fs::read(&file_name)?;
        let existing_hash = hash_bytes(&existing_file_contents);

        if hash == existing_hash {
            // if files are identical, then nothing to do
            // return the hash to the caller
            return Ok(hash);
        }
    }

    // ...if it doesn't, write the file with a .tmp extension in case of error
    let tmp_name = file_name.with_extension("tmp");
    std::fs::write(&tmp_name, file_bytes)?;

    // and then rename it and return the hash
    std::fs::rename(tmp_name, file_name)?;

    return Ok(hash)
}

// function to read an attachment
pub fn read_attachment(attachments_folder: &std::path::Path, file_hash: &str) -> std::io::Result<Vec<u8>> {
    std::fs::read(&attachments_folder.join(&file_hash))
}

// function to search attachment folder for orphaned attachments without entries in the database and remove them
pub fn sweep_attachments(attachments_folder: &std::path::Path, retained: &HashSet<String>, min_age: std::time::Duration) -> std::io::Result<usize> {
    // 1. get list of saved files
    let file_list = match std::fs::read_dir(attachments_folder) {
        Ok(file_list) => file_list,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };

    // Check each file and tally the deletions
    let mut deleted = 0;

    for file in file_list {
        let file = file?;

        // if that file is still listed in the database, keep it
        let file_name = file.file_name().to_string_lossy().to_string();
        if retained.contains(&file_name) {
            continue;
        }

        // or if its within the minimum_age window
        let file_age = file.metadata()?.modified()?.elapsed().unwrap_or(std::time::Duration::ZERO);
        if file_age < min_age {
            continue;
        }

        // otherwise, delete it
        std::fs::remove_file(file.path())?;
        deleted += 1;
    }

    // return sum total of deleted files
    Ok(deleted)
}

// Tests
#[cfg(test)]
mod tests {

use super::*;

    #[test]
    fn test_unix_text_is_text() {
        assert_eq!(
            classify_file(b"* TODO Buy milk\n"),
            FileContent::Utf8(String::from("* TODO Buy milk\n"))
        );
    }

    #[test]
    fn test_windows_text_is_text() {
        assert_eq!(
            classify_file(b"one\r\ntwo\r\n"),
            FileContent::Utf8(String::from("one\ntwo\n"))
        );
    }

    #[test]
    fn test_mixed_line_endings_is_text() {
        assert_eq!(
            classify_file(b"one\r\ntwo\n"),
            FileContent::Utf8(String::from("one\ntwo\n"))
        );
    }

    #[test]
    fn test_not_utf8_is_not_text() {
        assert_eq!(
            // Latin-1 é is not a valid utf-8 character
            classify_file(b"caf\xe9"),
            // same bytes
            FileContent::Binary(vec![99, 97, 102, 233])
        );
    }

    #[test]
    fn test_empty_file_is_text() {
        assert_eq!(
            classify_file(b""),
            FileContent::Utf8(String::from(""))
        );
    }

    #[test]
    fn test_file_containing_byte_zeros_is_binary() {
        assert_eq!(
            classify_file(b"h\0i\0"),
            FileContent::Binary(vec![104, 0, 105, 0])
        );
    }

    #[test]
    fn test_hash_known_value() {
        assert_eq!(
            hash_bytes(b"hello world"),
            String::from("b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9")
        );

        assert_ne!(
            hash_bytes(b"goodbye world"),
            String::from("b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9")
        );
    }

    #[test]
    fn test_save_attachment_writes_file() {
        // folder and file
        let file = b"\x89PNG map to atlantis";
        let tmp_path = std::env::temp_dir().join("pockethole").join("writetest1");

        // Clear the tmp folder
        let _ = std::fs::remove_dir_all(&tmp_path);

        // save the file
        let hash = save_attachment(&tmp_path, file).unwrap();

        // check the file is in the folder (with the hash name)
        let file_path = tmp_path.join(hash);
        assert!(file_path.exists());

        // check the file conents are correct
        let file_contents = std::fs::read(file_path).unwrap();
        assert_eq!(file_contents, file);

    }

        #[test]
    fn test_save_attachment_stores_duplicates_only_once() {
        // folder and file
        let file = b"\x89PNG map to atlantis";
        let tmp_path = std::env::temp_dir().join("pockethole").join("writetest2");

        // Clear the tmp folder
        let _ = std::fs::remove_dir_all(&tmp_path);

        // save the file
        let hash = save_attachment(&tmp_path, file).unwrap();

        // check the file is in the folder (with the hash name)
        let file_path = tmp_path.join(hash);
        assert!(file_path.exists());

        // save it again
        let hash = save_attachment(&tmp_path, file).unwrap();

        // check its still there
        let file_path = tmp_path.join(hash);
        assert!(file_path.exists());

        // check there is only one file there
        let file_count = std::fs::read_dir(tmp_path).unwrap().count();
        assert_eq!(file_count, 1);

    }

    #[test]
    fn test_read_attachment_reads_file() {
        // replicate the write part of the save_attachment test
        let file = b"\x89PNG map to atlantis";
        let tmp_path = std::env::temp_dir().join("pockethole").join("readtest1");
        let _ = std::fs::remove_dir_all(&tmp_path);
        let hash = save_attachment(&tmp_path, file).unwrap();

        // check that read_attachment gives back the same bytes as were written
        assert_eq!(read_attachment(&tmp_path, &hash).unwrap(), file);

    }

    #[test]
    fn test_sweep_attachments_deletes_unneeded_files() {
        // write a file into the folder and make sure it exists
        let file = b"\x89PNG map to atlantis";
        let tmp_path = std::env::temp_dir().join("pockethole").join("sweeptest1");
        let _ = std::fs::remove_dir_all(&tmp_path);
        let hash = save_attachment(&tmp_path, file).unwrap();
        let file_path = tmp_path.join(hash);
        assert!(file_path.exists());

        // sweep with nothing retained and no minimum age
        let deleted = sweep_attachments(&tmp_path, &HashSet::new(), std::time::Duration::ZERO).unwrap();

        // check that one file was deleted, and that it was this one
        assert_eq!(deleted, 1);
        assert!(!file_path.exists());
    }

    #[test]
    fn test_sweep_attachments_does_not_delete_needed_files() {
        // write a file into the folder and make sure it exists
        let file = b"\x89PNG map to atlantis";
        let tmp_path = std::env::temp_dir().join("pockethole").join("sweeptest2");
        let _ = std::fs::remove_dir_all(&tmp_path);
        let hash = save_attachment(&tmp_path, file).unwrap();
        let file_path = tmp_path.join(&hash);
        assert!(file_path.exists());

        let mut retained = HashSet::new();
        retained.insert(hash.to_string());

        // sweep, keeping retained, but with no minimum age
        let deleted = sweep_attachments(&tmp_path, &retained, std::time::Duration::ZERO).unwrap();

        // check that nothing was deleted and the file exists
        assert_eq!(deleted, 0);
        assert!(file_path.exists());
    }

    #[test]
    fn test_sweep_attachments_saves_recent_unneeded_files() {
        // write a file into the folder and make sure it exists
        let file = b"\x89PNG map to atlantis";
        let tmp_path = std::env::temp_dir().join("pockethole").join("sweeptest3");
        let _ = std::fs::remove_dir_all(&tmp_path);
        let hash = save_attachment(&tmp_path, file).unwrap();
        let file_path = tmp_path.join(hash);
        assert!(file_path.exists());

        // sweep with nothing retained but a minimum age of one hour
        let deleted = sweep_attachments(&tmp_path, &HashSet::new(), std::time::Duration::from_hours(1)).unwrap();

        // check that nothing was deleted, and that the file exists
        assert_eq!(deleted, 0);
        assert!(file_path.exists());
    }

    #[test]
    fn test_sweep_attachments_returns_zero_if_no_attachment_folder_exists() {
        // make sure the folder doesn't exist
        let tmp_path = std::env::temp_dir().join("pockethole").join("sweeptest4");
        let _ = std::fs::remove_dir_all(&tmp_path);

        // sweep
        let deleted = sweep_attachments(&tmp_path, &HashSet::new(), std::time::Duration::ZERO).unwrap();

        // check that it returns 0
        assert_eq!(deleted, 0);
    }
}