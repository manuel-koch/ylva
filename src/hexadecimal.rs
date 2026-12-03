// Copyright © 2026 Manuel Koch
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

/// Bytes of a digest kept by the short form (64 bits, 16 hexadecimal digits).
pub(crate) const SHORT_DIGEST_BYTES: usize = 8;

/// Encode a digest as lowercase hexadecimal, including leading zeroes.
pub(crate) fn hex_digest(bytes: &[u8]) -> String {
    const DIGITS: &[u8] = b"0123456789abcdef";
    let mut digest = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        digest.push(char::from(DIGITS[usize::from(byte >> 4)]));
        digest.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    digest
}

/// Encode the first [`SHORT_DIGEST_BYTES`] bytes of a digest as hexadecimal.
pub(crate) fn short_digest(bytes: &[u8]) -> String {
    hex_digest(&bytes[..SHORT_DIGEST_BYTES.min(bytes.len())])
}

/// Truncate a full hexadecimal digest to the short form of [`short_digest`].
pub(crate) fn short_hex_digest(hex: &str) -> &str {
    &hex[..(SHORT_DIGEST_BYTES * 2).min(hex.len())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_forms_keep_the_first_sixty_four_bits() {
        let digest: Vec<u8> = (0..32).collect();
        let full = hex_digest(&digest);
        assert_eq!(short_digest(&digest), "0001020304050607");
        assert_eq!(short_hex_digest(&full), "0001020304050607");
        assert_eq!(short_digest(&[1, 2]), "0102");
        assert_eq!(short_hex_digest("0a"), "0a");
    }
}
