//! Random names and secrets, and the SHA-256 by which secrets and blobs are known.

use sha2::{Digest as _, Sha256};

use crate::error::{Error, Result};

pub type Hash = [u8; 32];

pub fn sha256(bytes: &[u8]) -> Hash {
    Sha256::digest(bytes).into()
}

pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    bytes.iter().flat_map(|byte| [byte >> 4, byte & 15]).filter_map(|half| DIGITS.get(usize::from(half))).map(|&digit| char::from(digit)).collect()
}

/// Whether text is a SHA-256 as blobs are named: 64 lower hex digits.
pub fn is_hash(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(Error::internal)?;
    Ok(bytes)
}

/// 16 characters of `a-z2-7`: 80 bits, for designs, keys and shares.
pub fn id() -> Result<String> {
    const LETTERS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    Ok(random::<16>()?.iter().filter_map(|byte| LETTERS.get(usize::from(byte & 31))).map(|&letter| char::from(letter)).collect())
}

/// 32 random bytes as 43 base64url characters.
pub fn token() -> Result<String> {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let bytes = random::<32>()?;
    let (mut held, mut bits, mut text) = (0u32, 0, String::with_capacity(43));
    let letter = |index: u32| LETTERS.get((index & 63) as usize).map(|&letter| char::from(letter));
    for byte in bytes {
        held = (held << 8) | u32::from(byte);
        bits += 8;
        while bits >= 6 {
            bits -= 6;
            text.extend(letter(held >> bits));
        }
    }
    text.extend(letter(held << (6 - bits)));
    Ok(text)
}
