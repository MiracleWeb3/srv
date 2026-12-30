//! Ultra-fast SWAR ANSI/VT escape stripper and terminal text cleaner.
//!
//! Ports Go `internal/command/command.go` (`Clean`) with:
//! - 32-byte unrolled `u64` SWAR clean-ASCII validator returning `Cow::Borrowed`
//!   with **zero heap allocations** on clean lines/chunks.
//! - Zero-regex single-pass VT/CSI/OSC/DCS/ESC stripper for escape-bearing streams.
//! - Exact `\n` / `' '` borrow-safe byte verification (never misclassifying `0x0a 0x20`).

use std::borrow::Cow;

/// Returns `true` iff every byte is printable ASCII (`0x20..=0x7e`), `\n` (`0x0a`), or `\t` (`0x09`).
/// Uses runtime-dispatched 4x-unrolled AVX2 (128 bytes/iter) or SSE2 (64 bytes/iter) on x86_64,
/// with an exact signed-wrap range test: `(b + 1) as i8 > 32` holds iff `0x20 <= b <= 0x7e`.
#[inline]
pub fn is_clean_ascii(bytes: &[u8]) -> bool {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 availability verified via CPUID above; pointer reads stay strictly inside `bytes`.
            return unsafe { is_clean_ascii_avx2(bytes) };
        }
        #[cfg(target_arch = "x86_64")]
        {
            // SAFETY: SSE2 is architecturally mandatory on x86_64; pointer reads stay strictly inside `bytes`.
            return unsafe { is_clean_ascii_sse2(bytes) };
        }
    }
    #[allow(unreachable_code)]
    is_clean_ascii_scalar(bytes)
}

#[inline]
fn is_clean_ascii_byte(b: u8) -> bool {
    (b.wrapping_add(1) as i8 > 32) | (b == b'\n') | (b == b'\t')
}

#[inline]
fn is_clean_ascii_scalar(bytes: &[u8]) -> bool {
    let chunks = bytes.chunks_exact(32);
    let rem = chunks.remainder();
    for chunk in chunks {
        let mut ok = true;
        for &b in chunk {
            ok &= is_clean_ascii_byte(b);
        }
        if !ok {
            return false;
        }
    }
    for &b in rem {
        if !is_clean_ascii_byte(b) {
            return false;
        }
    }
    true
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
unsafe fn is_clean_ascii_avx2(bytes: &[u8]) -> bool {
    #[cfg(target_arch = "x86")]
    use std::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use std::arch::x86_64::*;

    let len = bytes.len();
    let ptr = bytes.as_ptr();
    let c_9 = _mm256_set1_epi8(9);
    let c_11 = _mm256_set1_epi8(11);
    let c_117 = _mm256_set1_epi8(117);
    let c_21 = _mm256_set1_epi8(21);

    let mut i = 0usize;
    let mut acc_max = _mm256_setzero_si256();
    let mut acc_min = _mm256_set1_epi8(-1);

    // 4x unrolled (128 bytes/iter), 4 ALU uops per 32-byte vector with zero compares in the loop.
    // Valid bytes {0x09, 0x0a, 0x20..=0x7e} iff unsigned (b - 9) <= 117 AND unsigned (b - 11) >= 21:
    //   0x00..=0x08 -> b-9 in 247..=255 (>117)
    //   0x09..=0x0a -> b-9 in 0..=1 (<=117), b-11 in 254..=255 (>=21)
    //   0x0b..=0x1f -> b-11 in 0..=20 (<21)
    //   0x20..=0x7e -> b-9 in 23..=117 (<=117), b-11 in 21..=115 (>=21)
    //   0x7f..=0xff -> b-9 in 118..=246 (>117)
    while i + 128 <= len {
        let v0 = _mm256_loadu_si256(ptr.add(i) as *const __m256i);
        let v1 = _mm256_loadu_si256(ptr.add(i + 32) as *const __m256i);
        let v2 = _mm256_loadu_si256(ptr.add(i + 64) as *const __m256i);
        let v3 = _mm256_loadu_si256(ptr.add(i + 96) as *const __m256i);

        let m01 = _mm256_max_epu8(_mm256_sub_epi8(v0, c_9), _mm256_sub_epi8(v1, c_9));
        let m23 = _mm256_max_epu8(_mm256_sub_epi8(v2, c_9), _mm256_sub_epi8(v3, c_9));
        acc_max = _mm256_max_epu8(acc_max, _mm256_max_epu8(m01, m23));

        let n01 = _mm256_min_epu8(_mm256_sub_epi8(v0, c_11), _mm256_sub_epi8(v1, c_11));
        let n23 = _mm256_min_epu8(_mm256_sub_epi8(v2, c_11), _mm256_sub_epi8(v3, c_11));
        acc_min = _mm256_min_epu8(acc_min, _mm256_min_epu8(n01, n23));

        i += 128;
    }
    while i + 32 <= len {
        let v = _mm256_loadu_si256(ptr.add(i) as *const __m256i);
        acc_max = _mm256_max_epu8(acc_max, _mm256_sub_epi8(v, c_9));
        acc_min = _mm256_min_epu8(acc_min, _mm256_sub_epi8(v, c_11));
        i += 32;
    }
    // Overlapping final 32-byte vector load if len >= 32 and tail remains.
    if i < len && len >= 32 {
        let v = _mm256_loadu_si256(ptr.add(len - 32) as *const __m256i);
        acc_max = _mm256_max_epu8(acc_max, _mm256_sub_epi8(v, c_9));
        acc_min = _mm256_min_epu8(acc_min, _mm256_sub_epi8(v, c_11));
        i = len;
    }
    let max_ok = _mm256_cmpeq_epi8(_mm256_max_epu8(acc_max, c_117), c_117);
    let min_ok = _mm256_cmpeq_epi8(_mm256_min_epu8(acc_min, c_21), c_21);
    if _mm256_movemask_epi8(_mm256_and_si256(max_ok, min_ok)) != -1i32 {
        return false;
    }
    while i < len {
        if !is_clean_ascii_byte(*ptr.add(i)) {
            return false;
        }
        i += 1;
    }
    true
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
unsafe fn is_clean_ascii_sse2(bytes: &[u8]) -> bool {
    use std::arch::x86_64::*;

    let len = bytes.len();
    let ptr = bytes.as_ptr();
    let c_9 = _mm_set1_epi8(9);
    let c_11 = _mm_set1_epi8(11);
    let c_117 = _mm_set1_epi8(117);
    let c_21 = _mm_set1_epi8(21);

    let mut i = 0usize;
    let mut acc_max = _mm_setzero_si128();
    let mut acc_min = _mm_set1_epi8(-1);

    while i + 64 <= len {
        let v0 = _mm_loadu_si128(ptr.add(i) as *const __m128i);
        let v1 = _mm_loadu_si128(ptr.add(i + 16) as *const __m128i);
        let v2 = _mm_loadu_si128(ptr.add(i + 32) as *const __m128i);
        let v3 = _mm_loadu_si128(ptr.add(i + 48) as *const __m128i);

        let m01 = _mm_max_epu8(_mm_sub_epi8(v0, c_9), _mm_sub_epi8(v1, c_9));
        let m23 = _mm_max_epu8(_mm_sub_epi8(v2, c_9), _mm_sub_epi8(v3, c_9));
        acc_max = _mm_max_epu8(acc_max, _mm_max_epu8(m01, m23));

        let n01 = _mm_min_epu8(_mm_sub_epi8(v0, c_11), _mm_sub_epi8(v1, c_11));
        let n23 = _mm_min_epu8(_mm_sub_epi8(v2, c_11), _mm_sub_epi8(v3, c_11));
        acc_min = _mm_min_epu8(acc_min, _mm_min_epu8(n01, n23));

        i += 64;
    }
    while i + 16 <= len {
        let v = _mm_loadu_si128(ptr.add(i) as *const __m128i);
        acc_max = _mm_max_epu8(acc_max, _mm_sub_epi8(v, c_9));
        acc_min = _mm_min_epu8(acc_min, _mm_sub_epi8(v, c_11));
        i += 16;
    }
    if i < len && len >= 16 {
        let v = _mm_loadu_si128(ptr.add(len - 16) as *const __m128i);
        acc_max = _mm_max_epu8(acc_max, _mm_sub_epi8(v, c_9));
        acc_min = _mm_min_epu8(acc_min, _mm_sub_epi8(v, c_11));
        i = len;
    }
    let max_ok = _mm_cmpeq_epi8(_mm_max_epu8(acc_max, c_117), c_117);
    let min_ok = _mm_cmpeq_epi8(_mm_min_epu8(acc_min, c_21), c_21);
    if _mm_movemask_epi8(_mm_and_si128(max_ok, min_ok)) != 0xffff {
        return false;
    }
    while i < len {
        if !is_clean_ascii_byte(*ptr.add(i)) {
            return false;
        }
        i += 1;
    }
    true
}

/// Zero-allocation fast-path cleaner: borrows `s` directly when already clean ASCII,
/// otherwise strips ANSI/VT escape sequences and non-whitespace control characters in one pass.
#[inline]
pub fn clean(s: &str) -> Cow<'_, str> {
    if s.is_empty() || is_clean_ascii(s.as_bytes()) {
        return Cow::Borrowed(s);
    }
    Cow::Owned(clean_slow(s))
}

/// Single-pass VT escape stripper + control character filter.
/// Handles CSI (`ESC [`), OSC (`ESC ] ... BEL/ST`), DCS/PM/APC (`ESC P/^/_ ... ST`),
/// 2-byte ESC sequences, and Unicode C0/C1 controls while preserving `\n`, `\t`, and valid UTF-8.
pub fn clean_slow(s: &str) -> String {
    let bytes = s.as_bytes();
    let n = bytes.len();
    let mut out = String::with_capacity(n);
    let mut i = 0usize;

    while i < n {
        let b = bytes[i];
        if b == 0x1b {
            // ESC sequence
            i += 1;
            if i >= n {
                break;
            }
            match bytes[i] {
                b'[' => {
                    // CSI: parameter bytes 0x30..=0x3f, intermediate 0x20..=0x2f, final 0x40..=0x7e
                    i += 1;
                    while i < n && !(0x40..=0x7e).contains(&bytes[i]) {
                        i += 1;
                    }
                    if i < n {
                        i += 1;
                    }
                }
                b']' | b'P' | b'^' | b'_' | b'X' => {
                    // OSC / DCS / PM / APC / SOS terminated by BEL (0x07) or ST (ESC \)
                    i += 1;
                    while i < n {
                        if bytes[i] == 0x07 {
                            i += 1;
                            break;
                        }
                        if bytes[i] == 0x1b && i + 1 < n && bytes[i + 1] == b'\\' {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                }
                b'(' | b')' | b'*' | b'+' | b'-' | b'.' | b'/' => {
                    // Character set designation (ESC ( B, etc.)
                    i = (i + 2).min(n);
                }
                _ => {
                    // Single-byte ESC sequence (ESC 7, ESC 8, ESC c, ESC =, etc.)
                    i += 1;
                }
            }
            continue;
        }
        if b < 0x80 {
            if b >= 0x20 && b != 0x7f || b == b'\n' || b == b'\t' {
                // Bulk copy contiguous clean ASCII run via memchr-like scan
                let start = i;
                i += 1;
                while i < n {
                    let c = bytes[i];
                    if c >= 0x7f || (c < 0x20 && c != b'\n' && c != b'\t') {
                        break;
                    }
                    i += 1;
                }
                // SAFETY: slice contains only ASCII bytes 0x09, 0x0a, 0x20..=0x7e.
                out.push_str(unsafe { std::str::from_utf8_unchecked(&bytes[start..i]) });
            } else {
                i += 1;
            }
        } else {
            // Multi-byte UTF-8 scalar
            let ch = s[i..].chars().next().unwrap();
            let clen = ch.len_utf8();
            if !ch.is_control() {
                out.push(ch);
            }
            i += clen;
        }
    }
    out
}

/// Naive baseline (char-by-char state machine always allocating a new `String`), used by `perf_proof`.
pub fn clean_naive_baseline(s: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\x1b' {
            i += 1;
            if i < chars.len() && chars[i] == '[' {
                i += 1;
                while i < chars.len() && !('@'..='~').contains(&chars[i]) {
                    i += 1;
                }
                if i < chars.len() {
                    i += 1;
                }
            } else if i < chars.len() && chars[i] == ']' {
                i += 1;
                while i < chars.len() && chars[i] != '\x07' {
                    if chars[i] == '\x1b' && i + 1 < chars.len() && chars[i + 1] == '\\' {
                        i += 2;
                        break;
                    }
                    i += 1;
                }
                if i < chars.len() && chars[i] == '\x07' {
                    i += 1;
                }
            } else if i < chars.len() {
                i += 1;
            }
            continue;
        }
        if !ch.is_control() || ch == '\n' || ch == '\t' {
            out.push(ch);
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_borrows_clean_ascii_including_newline_space_edge_case() {
        let s = "hello world\n next line\twith tabs 1234567890123456789012345678901234567890";
        let res = clean(s);
        assert!(matches!(res, Cow::Borrowed(_)));
        assert_eq!(res.as_ref(), s);
    }

    #[test]
    fn clean_strips_csi_osc_and_controls_preserving_utf8() {
        let raw = "\x1b[32m✓\x1b[0m \x1b]0;Title\x07Привет\r\n\x1b[1;31merr\x1b[0m\x00";
        assert_eq!(clean(raw).as_ref(), "✓ Привет\nerr");
    }

    #[test]
    fn simd_is_clean_ascii_exhaustive_all_256_bytes_and_tail_offsets() {
        for b in 0u8..=255u8 {
            let expected = (0x20..=0x7e).contains(&b) || b == b'\n' || b == b'\t';
            assert_eq!(is_clean_ascii_byte(b), expected, "byte 0x{b:02x}");
            for len in [1usize, 15, 16, 31, 32, 33, 64, 127, 128, 129, 165] {
                for pos in [0usize, len / 2, len - 1] {
                    let mut buf = vec![b'a'; len];
                    buf[pos] = b;
                    assert_eq!(
                        is_clean_ascii(&buf),
                        expected,
                        "byte 0x{b:02x} at pos {pos}/{len}"
                    );
                }
            }
        }
    }
}
