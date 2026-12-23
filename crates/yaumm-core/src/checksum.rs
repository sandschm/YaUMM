//! Checksums as published next to downloads.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use md5::Md5;
use sha2::{Digest, Sha256, Sha512};

const BUFFER_SIZE: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    /// Only protects against damage, not against forgery. GOG offers nothing else.
    Md5,
    Sha256,
    Sha512,
}

impl Algorithm {
    const fn hex_length(self) -> usize {
        match self {
            Self::Md5 => 32,
            Self::Sha256 => 64,
            Self::Sha512 => 128,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checksum {
    algorithm: Algorithm,
    hex: String,
}

impl Checksum {
    /// Accepts the bare value or a line such as `<value>  <file name>`.
    pub fn parse(algorithm: Algorithm, text: &str) -> Option<Self> {
        let hex = text.split_whitespace().next()?.to_lowercase();
        let is_valid =
            hex.len() == algorithm.hex_length() && hex.chars().all(|c| c.is_ascii_hexdigit());
        is_valid.then_some(Self { algorithm, hex })
    }

    pub fn matches(&self, file: &Path) -> io::Result<bool> {
        let actual = match self.algorithm {
            Algorithm::Md5 => digest::<Md5>(file),
            Algorithm::Sha256 => digest::<Sha256>(file),
            Algorithm::Sha512 => digest::<Sha512>(file),
        }?;
        Ok(actual == self.hex)
    }
}

fn digest<D: Digest>(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = D::new();
    let mut buffer = vec![0; BUFFER_SIZE];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn files_are_compared_with_every_algorithm() {
        let folder = TempDir::new().unwrap();
        let file = folder.path().join("file");
        fs::write(&file, "hello world").unwrap();
        for (algorithm, text) in [
            (Algorithm::Md5, "5EB63BBBE01EEED093CB22BB8F5ACDC3"),
            (
                Algorithm::Sha256,
                "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9  file",
            ),
            (
                Algorithm::Sha512,
                "309ecc489c12d6eb4cc40f50c902f2b4d0ed77ee511a7c7a9bcd3ca86d4cd86f989dd35bc5ff499670da34255b45b0cfd830e81f605dcf7dc5542e93ae9cd76f",
            ),
        ] {
            assert!(
                Checksum::parse(algorithm, text)
                    .unwrap()
                    .matches(&file)
                    .unwrap()
            );
        }
        let other = Checksum::parse(Algorithm::Md5, &"0".repeat(32)).unwrap();
        assert!(!other.matches(&file).unwrap());
    }

    #[test]
    fn invalid_values_are_rejected() {
        for text in ["", "no_check", "<html>", &"g".repeat(64), &"0".repeat(63)] {
            assert_eq!(Checksum::parse(Algorithm::Sha256, text), None, "{text}");
        }
    }
}
