//! What the names consist of that players choose for a character, a guild or a pet.

/// Whether `name` has only letters, digits and `_` of ASCII. This is the smallest of
/// the six tables in the client's `abusefilter.txt` [V PK2]; which one the original's
/// servers go by is [U]. They also take no word of their abuse list
/// [F OpenVSRO, 3fd41c714], which is open.
pub(crate) fn is_allowed(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}
