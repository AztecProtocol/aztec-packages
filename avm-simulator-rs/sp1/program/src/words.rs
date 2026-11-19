//! Encoded inputs read in place.

/// `bytes` as the 64-bit words it holds, where they are. SP1 reads each input to an address aligned
/// for words, so the words of an encoded input need no copy.
pub fn as_words(bytes: &[u8]) -> &[u64] {
    assert!(
        bytes.len().is_multiple_of(8) && bytes.as_ptr().cast::<u64>().is_aligned(),
        "the input is not whole words aligned for them"
    );
    // SAFETY: the pointer is aligned for `u64` and valid for reading `bytes.len()` bytes, which is
    // `bytes.len() / 8` words; any eight bytes are a valid `u64`, and the slice borrows `bytes`.
    unsafe { core::slice::from_raw_parts(bytes.as_ptr().cast(), bytes.len() / 8) }
}
