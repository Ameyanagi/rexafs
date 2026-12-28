//! Reproducible identifiers for saved fit inputs.
use sha2::{Digest, Sha256};
use std::fmt::Write;

pub(super) fn sha256(bytes: &[u8]) -> String {
    let mut digest = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(digest, "{byte:02x}").unwrap();
    }
    digest
}
