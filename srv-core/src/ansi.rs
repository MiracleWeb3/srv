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
    let ones = _mm256_set1_epi8(1);
    let thirty_two = _mm256_set1_epi8(32);
    let c_nl = _mm256_set1_epi8(b'\n' as i8);
    let c_tab = _mm256_set1_epi8(b'\t' as i8);

    #[inline(always)]
    unsafe fn check32(
        v: __m256i,
        ones: __m256i,
        thirty_two: __m256i,
        c_nl: __m256i,
        c_tab: __m256i,
    ) -> __m256i {
        // (b + 1) as i8 > 32 is 0xFF iff 0x20 <= b <= 0x7e (all 0x00..0x1f and 0x7f..0xff yield 0x00).
        let printable = _mm256_cmpgt_epi8(_mm256_add_epi8(v, ones), thirty_two);
        let ws = _mm256_or_si256(_mm256_cmpeq_epi8(v, c_nl), _mm256_cmpeq_epi8(v, c_tab));
        _mm256_or_si256(printable, ws)
    }

    let mut i = 0usize;
    let mut acc = _mm256_set1_epi8(-1);

    // 4x unrolled (128 bytes per loop) to saturate Zen/Intel dual 256-bit load ports.
    while i + 128 <= len {
        let v0 = _mm256_loadu_si256(ptr.add(i) as *const __m256i);
        let v1 = _mm256_loadu_si256(ptr.add(i + 32) as *const __m256i);
        let v2 = _mm256_loadu_si256(ptr.add(i + 64) as *const __m256i);
        let v3 = _mm256_loadu_si256(ptr.add(i + 96) as *const __m256i);

        let ok0 = check32(v0, ones, thirty_two, c_nl, c_tab);
        let ok1 = check32(v1, ones, thirty_two, c_nl, c_tab);
        let ok2 = check32(v2, ones, thirty_two, c_nl, c_tab);
        let ok3 = check32(v3, ones, thirty_two, c_nl, c_tab);

        let block_ok = _mm256_and_si256(_mm256_and_si256(ok0, ok1), _mm256_and_si256(ok2, ok3));
        acc = _mm256_and_si256(acc, block_ok);
        i += 128;
    }
    while i + 32 <= len {
        let v = _mm256_loadu_si256(ptr.add(i) as *const __m256i);
        acc = _mm256_and_si256(acc, check32(v, ones, thirty_two, c_nl, c_tab));
        i += 32;
    }
    if _mm256_movemask_epi8(acc) != -1i32 {
        return false;
    }
    // Overlapping final 32-byte vector load if len >= 32 and tail remains.
    if i < len && len >= 32 {
        let v = _mm256_loadu_si256(ptr.add(len - 32) as *const __m256i);
        return _mm256_movemask_epi8(check32(v, ones, thirty_two, c_nl, c_tab)) == -1i32;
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
    let ones = _mm_set1_epi8(1);
    let thirty_two = _mm_set1_epi8(32);
    let c_nl = _mm_set1_epi8(b'\n' as i8);
    let c_tab = _mm_set1_epi8(b'\t' as i8);

    #[inline(always)]
    unsafe fn check16(
        v: __m128i,
        ones: __m128i,
        thirty_two: __m128i,
        c_nl: __m128i,
        c_tab: __m128i,
    ) -> __m128i {
        let printable = _mm_cmpgt_epi8(_mm_add_epi8(v, ones), thirty_two);
        let ws = _mm_or_si128(_mm_cmpeq_epi8(v, c_nl), _mm_cmpeq_epi8(v, c_tab));
        _mm_or_si128(printable, ws)
    }

    let mut i = 0usize;
    let mut acc = _mm_set1_epi8(-1);
    while i + 64 <= len {
        let ok0 = check16(_mm_loadu_si128(ptr.add(i) as *const __m128i), ones, thirty_two, c_nl, c_tab);
        let ok1 = check16(_mm_loadu_si128(ptr.add(i + 16) as *const __m128i), ones, thirty_two, c_nl, c_tab);
        let ok2 = check16(_mm_loadu_si128(ptr.add(i + 32) as *const __m128i), ones, thirty_two, c_nl, c_tab);
        let ok3 = check16(_mm_loadu_si128(ptr.add(i + 48) as *const __m128i), ones, thirty_two, c_nl, c_tab);
        acc = _mm_and_si128(acc, _mm_and_si128(_mm_and_si128(ok0, ok1), _mm_and_si128(ok2, ok3)));
        i += 64;
    }
    while i + 16 <= len {
        acc = _mm_and_si128(acc, check16(_mm_loadu_si128(ptr.add(i) as *const __m128i), ones, thirty_two, c_nl, c_tab));
        i += 16;
    }
    if _mm_movemask_epi8(acc) != 0xffff {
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
