//! Number formatting for explanations: "115.2 kHz", "8.68 µs", "115,200", "4F". The rules follow
//! Signal Detective's, so evidence texts read the same (four significant digits, trailing zeros
//! dropped).

/// Rounds a decimal digit string half up at `keep` digits (JavaScript's rule for `toFixed` and
/// `toPrecision`: of two equally near results, the larger magnitude). Returns the kept digits and
/// whether rounding carried into a new leading digit.
fn round_half_up(digits: &[u8], keep: usize) -> (Vec<u8>, bool) {
    let mut out: Vec<u8> = digits[..keep.min(digits.len())].to_vec();
    if digits.get(keep).is_some_and(|&d| d >= b'5') {
        let mut i = out.len();
        loop {
            if i == 0 {
                out.insert(0, b'1');
                return (out, true);
            }
            i -= 1;
            if out[i] == b'9' {
                out[i] = b'0';
            } else {
                out[i] += 1;
                break;
            }
        }
    }
    (out, false)
}

/// Digits asked for beyond the ones kept, to decide the rounding. A correctly rounded expansion
/// with a few guard digits decides it unless the guard digits are exactly a 5 and zeros: only then
/// is the long, exact expansion needed. The quick way is some ten times faster, and decoders
/// format several numbers for every frame.
const GUARD: usize = 8;

/// Whether guard digits leave "half or more?" open: a 5 and then zeros may have been rounded to
/// from either side of the half.
fn undecided(guard: &[u8]) -> bool {
    guard.first() == Some(&b'5') && guard[1..].iter().all(|&d| d == b'0')
}

/// Text written into a fixed buffer, so that formatting a number allocates only its result.
struct Short<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Short<N> {
    /// `None` when the text does not fit.
    fn of(args: std::fmt::Arguments<'_>) -> Option<Self> {
        let mut s = Short { bytes: [0; N], len: 0 };
        std::fmt::Write::write_fmt(&mut s, args).ok()?;
        Some(s)
    }
}

impl<const N: usize> std::fmt::Write for Short<N> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let to = self.len + s.len();
        self.bytes.get_mut(self.len..to).ok_or(std::fmt::Error)?.copy_from_slice(s.as_bytes());
        self.len = to;
        Ok(())
    }
}

/// Adds one to decimal digits in place, passing over anything that is not a digit (a decimal
/// point). Returns whether it carried out of the first digit, leaving all zeros.
fn increment(digits: &mut [u8]) -> bool {
    for d in digits.iter_mut().rev().filter(|d| d.is_ascii_digit()) {
        if *d == b'9' {
            *d = b'0';
        } else {
            *d += 1;
            return false;
        }
    }
    true
}

/// `x` with `digits` significant digits, trailing zeros dropped ("26.04", "300", "1"), rounded
/// like JavaScript's `toPrecision`.
pub fn sig(x: f64, digits: usize) -> String {
    if x == 0.0 || !x.is_finite() {
        return if x.is_finite() { "0".into() } else { "–".into() };
    }
    let digits = digits.max(1);
    sig_quick(x, digits).unwrap_or_else(|| sig_exact(x, digits))
}

/// [`sig`] from a short expansion; `None` where that cannot decide the rounding or the plain
/// form is not certain to be what [`sig_exact`] writes.
fn sig_quick(x: f64, digits: usize) -> Option<String> {
    // up to 17 digits come quickly; more than 15 kept leaves too few to guard with, and up to 15
    // digits name one double, whose shortest form is then those digits
    if digits > 15 {
        return None;
    }
    let guard = GUARD.min(17 - digits);
    let e = Short::<32>::of(format_args!("{:.*e}", digits + guard - 1, x.abs()))?;
    let text = &e.bytes[..e.len];
    let at = text.iter().position(|&b| b == b'e')?;
    let mut exp: i32 = std::str::from_utf8(&text[at + 1..]).ok()?.parse().ok()?;
    // "d.ddd": the digits without the point
    let mut kept = [b'0'; 17];
    kept[0] = text[0];
    let rest = text.get(2..at).unwrap_or(&[]);
    kept[1..=rest.len()].copy_from_slice(rest);
    let (kept, guard) = kept[..digits + guard].split_at_mut(digits);
    if undecided(guard) {
        return None;
    }
    if guard[0] >= b'5' && increment(kept) {
        kept[0] = b'1';
        exp += 1;
    }
    if !(-300..=300).contains(&exp) {
        return None;
    }
    // without an exponent and without trailing zeros, as Display writes a double
    let used = kept.iter().rposition(|&d| d != b'0').map_or(1, |i| i + 1);
    let kept = &kept[..used];
    let mut out = String::with_capacity(used + exp.unsigned_abs() as usize + 3);
    if x < 0.0 {
        out.push('-');
    }
    if exp < 0 {
        out.push_str("0.");
        for _ in 1..exp.unsigned_abs() {
            out.push('0');
        }
        out.extend(kept.iter().map(|&d| d as char));
        return Some(out);
    }
    let int_len = exp.unsigned_abs() as usize + 1;
    for i in 0..int_len.max(used) {
        if i == int_len {
            out.push('.');
        }
        out.push(kept.get(i).map_or('0', |&d| d as char));
    }
    Some(out)
}

/// [`sig`] from the exact decimal expansion, far past the digits kept.
fn sig_exact(x: f64, digits: usize) -> String {
    let e = format!("{:.*e}", digits + 30, x.abs());
    let (mantissa, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let mut exp: i32 = exp.parse().unwrap_or(0);
    let all: Vec<u8> = mantissa.bytes().filter(u8::is_ascii_digit).collect();
    let (mut kept, carried) = round_half_up(&all, digits);
    if carried {
        exp += 1;
        kept.truncate(digits);
    }
    let (first, rest) = kept.split_at(1);
    let text = format!(
        "{}{}.{}e{exp}",
        if x < 0.0 { "-" } else { "" },
        String::from_utf8_lossy(first),
        String::from_utf8_lossy(rest)
    );
    // Display of f64 is the shortest exact form: "26.04", "300", "12350"
    text.parse::<f64>().map_or(text, |v| format!("{v}"))
}

/// `x` with `decimals` decimals ("30.0", "1.50"), rounded like JavaScript's `toFixed`.
pub fn fixed(x: f64, decimals: usize) -> String {
    if !x.is_finite() {
        return "–".into();
    }
    fixed_quick(x, decimals).unwrap_or_else(|| fixed_exact(x, decimals))
}

/// [`fixed`] from a short expansion; `None` where that cannot decide the rounding (or is long).
fn fixed_quick(x: f64, decimals: usize) -> Option<String> {
    let mut e = Short::<40>::of(format_args!("{:.*}", decimals + GUARD, x.abs()))?;
    // "iii.fffgggggggg"
    let (kept, guard) = e.bytes[..e.len].split_at_mut(e.len - GUARD);
    if undecided(guard) {
        return None;
    }
    let carried = guard[0] >= b'5' && increment(kept);
    let kept = if decimals == 0 { &kept[..kept.len() - 1] } else { &*kept };
    let mut out = String::with_capacity(kept.len() + 2);
    if x < 0.0 && (carried || kept.iter().any(|d| (b'1'..=b'9').contains(d))) {
        out.push('-');
    }
    if carried {
        out.push('1');
    }
    out.extend(kept.iter().map(|&d| d as char));
    Some(out)
}

/// [`fixed`] from the exact decimal expansion, far past the decimals kept.
fn fixed_exact(x: f64, decimals: usize) -> String {
    let exact = format!("{:.*}", decimals + 30, x.abs());
    let (int_part, frac) = exact.split_once('.').unwrap_or((&exact, ""));
    let all: Vec<u8> = int_part.bytes().chain(frac.bytes()).collect();
    let (kept, _) = round_half_up(&all, int_part.len() + decimals);
    let int_len = kept.len() - decimals;
    let mut out = String::new();
    if x < 0.0 && kept.iter().any(|&d| d != b'0') {
        out.push('-');
    }
    out.push_str(&String::from_utf8_lossy(&kept[..int_len]));
    if decimals > 0 {
        out.push('.');
        out.push_str(&String::from_utf8_lossy(&kept[int_len..]));
    }
    out
}

fn trim_zeros(mut s: String) -> String {
    if s.contains('.') {
        let len = s.trim_end_matches('0').trim_end_matches('.').len();
        s.truncate(len);
    }
    s
}

/// A frequency with a sensible unit: "115.2 kHz", "1 MHz", "50 Hz".
pub fn hz(f: f64) -> String {
    if !f.is_finite() {
        return "–".into();
    }
    let a = f.abs();
    if a >= 1e6 {
        format!("{} MHz", trim_zeros(fixed(f / 1e6, if a >= 1e7 { 1 } else { 3 })))
    } else if a >= 1e3 {
        format!("{} kHz", trim_zeros(fixed(f / 1e3, if a >= 1e4 { 1 } else { 2 })))
    } else {
        format!("{} Hz", trim_zeros(fixed(f, 1)))
    }
}

/// A sample rate: "100 MS/s", "1 GS/s", "250 kS/s". Samples per second, not a frequency, so it
/// is never written in Hz.
pub fn rate(sps: f64) -> String {
    if !sps.is_finite() {
        return "–".into();
    }
    let a = sps.abs();
    if a >= 1e9 {
        format!("{} GS/s", trim_zeros(fixed(sps / 1e9, 3)))
    } else if a >= 1e6 {
        format!("{} MS/s", trim_zeros(fixed(sps / 1e6, if a >= 1e7 { 1 } else { 3 })))
    } else if a >= 1e3 {
        format!("{} kS/s", trim_zeros(fixed(sps / 1e3, if a >= 1e4 { 1 } else { 2 })))
    } else {
        format!("{} S/s", trim_zeros(fixed(sps, 1)))
    }
}

/// A duration with four significant digits: "8.68 µs", "1.5 ms", "20 ns".
pub fn time(t: f64) -> String {
    if !t.is_finite() {
        return "–".into();
    }
    let a = t.abs();
    if a >= 1.0 {
        format!("{} s", sig(t, 4))
    } else if a >= 1e-3 {
        format!("{} ms", sig(t * 1e3, 4))
    } else if a >= 1e-6 {
        format!("{} µs", sig(t * 1e6, 4))
    } else {
        format!("{} ns", sig(t * 1e9, 4))
    }
}

/// "0x4F" style, at least `width` hex digits.
pub fn hex(n: u64, width: usize) -> String {
    format!("0x{n:0width$X}")
}

/// "4F" style.
pub fn hex2(n: u64) -> String {
    format!("{n:02X}")
}

/// A whole number with thousands separators: "115,200".
pub fn int(n: f64) -> String {
    let r = n.round();
    let neg = r < 0.0;
    let digits = format!("{:.0}", r.abs());
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if neg { format!("-{out}") } else { out }
}

/// "30.0 %".
pub fn pct(x: f64, digits: usize) -> String {
    format!("{} %", fixed(x * 100.0, digits))
}

/// Printable form of one byte for text views.
pub fn char_of(b: u8) -> String {
    match b {
        0x0d => "\\r".into(),
        0x0a => "\\n".into(),
        0x09 => "\\t".into(),
        0x20..=0x7e => (b as char).to_string(),
        _ => "·".into(),
    }
}

pub fn as_text(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char_of(b)).collect()
}

/// One decoded value as `format` writes it: "A", "41", "65", "01000001". Hex and binary are padded
/// to whole bytes. A value wider than a byte has no character, so ASCII writes it in hex; negative
/// and fractional values (audio samples, measurements) are written as decimals in every format.
pub fn value_as(value: f64, format: crate::types::DataFormat) -> String {
    use crate::types::DataFormat;
    if !value.is_finite() {
        return "–".into();
    }
    if value.fract() != 0.0 {
        return sig(value, 6);
    }
    if value < 0.0 || value >= 18_446_744_073_709_551_616.0 {
        return format!("{value:.0}");
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = value as u64;
    let bytes = ((64 - n.leading_zeros() as usize).div_ceil(8)).max(1);
    match format {
        DataFormat::Ascii if let Ok(b) = u8::try_from(n) => char_of(b),
        DataFormat::Ascii | DataFormat::Hex => format!("{n:0w$X}", w = bytes * 2),
        DataFormat::Decimal => n.to_string(),
        DataFormat::Binary => format!("{n:0w$b}", w = bytes * 8),
    }
}

/// Values joined into one string: ASCII runs together ("OK\r\n"), the others with spaces.
pub fn values_as(values: impl IntoIterator<Item = f64>, format: crate::types::DataFormat) -> String {
    let parts = values.into_iter().map(|v| value_as(v, format));
    if format == crate::types::DataFormat::Ascii {
        parts.collect()
    } else {
        parts.collect::<Vec<_>>().join(" ")
    }
}

/// "s" for plural counts.
pub fn s(n: u64) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// Capitalises the first letter.
pub fn cap(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_signal_detective() {
        assert_eq!(time(1.0 / 57600.0), "17.36 µs");
        assert_eq!(time(1.0 / 38400.0), "26.04 µs");
        assert_eq!(time(0.001), "1 ms");
        assert_eq!(time(0.0003), "300 µs");
        assert_eq!(time(2e-8), "20 ns");
        assert_eq!(time(1.5), "1.5 s");
        assert_eq!(hz(1000.0), "1 kHz");
        assert_eq!(hz(115_200.0), "115.2 kHz");
        assert_eq!(hz(100_000.0), "100 kHz");
        assert_eq!(hz(1e6), "1 MHz");
        assert_eq!(hz(12.5e6), "12.5 MHz");
        assert_eq!(hz(50.0), "50 Hz");
        // sample rates are samples per second, not a frequency
        assert_eq!(rate(1e9), "1 GS/s");
        assert_eq!(rate(100e6), "100 MS/s");
        assert_eq!(rate(4e6), "4 MS/s");
        assert_eq!(rate(250e3), "250 kS/s");
        assert_eq!(rate(500.0), "500 S/s");
        assert_eq!(rate(f64::NAN), "–");
        assert_eq!(int(115_200.0), "115,200");
        assert_eq!(int(999.0), "999");
        assert_eq!(int(1_234_567.4), "1,234,567");
        assert_eq!(hex(0x27, 2), "0x27");
        assert_eq!(hex2(0x4f), "4F");
        assert_eq!(pct(0.3, 1), "30.0 %");
        assert_eq!(as_text(b"OK\r\n\x01"), "OK\\r\\n·");
        assert_eq!(sig(12345.0, 4), "12350");
        assert_eq!(sig(9.9996, 4), "10");
        assert_eq!(sig(-0.00012345, 3), "-0.000123");
        assert_eq!(fixed(0.25, 1), "0.3");
        assert_eq!(fixed(2.5, 0), "3");
        assert_eq!(fixed(9.96, 1), "10.0");
        assert_eq!(fixed(-1.25, 1), "-1.3");
        assert_eq!(fixed(1.0 / 3.0, 3), "0.333");
    }

    #[test]
    fn the_quick_rounding_agrees_with_the_exact_expansion() {
        // halves a double holds exactly (rounded up), near-halves it does not, and the ends
        let mut values = vec![
            0.5,
            1.5,
            2.5,
            0.25,
            0.125,
            1.125,
            12.25,
            12.345,
            0.15,
            1.005,
            8.345,
            2.675,
            1e-7,
            123_456.5,
            9.9995,
            9.99949999,
            99.95,
            999.95,
            0.000_999_95,
            4.35,
            0.045,
            1e21,
            1.5e-300,
            4e-320,
            1e300,
            f64::MAX,
            f64::MIN_POSITIVE,
            5e-324,
            0.1 + 0.2,
            1.0 / 3.0,
            2.0 / 3.0,
            1e15 + 0.5,
            0.999_999_999,
        ];
        // and a spread of ordinary ones (a fixed sequence, so a failure can be repeated)
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        for _ in 0..4_000 {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let mantissa = (state >> 11) as f64 / (1u64 << 53) as f64;
            let exp = i32::try_from((state >> 3) % 31).unwrap() - 15;
            values.push(mantissa * 10f64.powi(exp));
            // short decimals, where exact halves are common
            values.push(((state >> 40) % 100_000) as f64 / 1000.0);
            values.push(((state >> 40) % 100_000) as f64 / 64.0);
        }
        let (mut quick, mut all) = (0, 0);
        for x in values.iter().flat_map(|&x| [x, -x]) {
            for digits in [1, 2, 3, 4, 6, 15, 16, 17] {
                assert_eq!(sig(x, digits), sig_exact(x, digits), "sig({x:e}, {digits})");
                quick += usize::from(sig_quick(x, digits).is_some());
            }
            for decimals in [0, 1, 2, 3, 6] {
                assert_eq!(fixed(x, decimals), fixed_exact(x, decimals), "fixed({x:e}, {decimals})");
                quick += usize::from(fixed_quick(x, decimals).is_some());
            }
            all += 13;
            // the exact expansion is the exception: 16 and 17 digits, and the true halves
            assert!(quick * 10 > all * 6, "{quick} of {all} took the quick way");
        }
    }

    #[test]
    fn values_in_each_data_format() {
        use crate::types::DataFormat::{Ascii, Binary, Decimal, Hex};
        for (v, ascii, hex, dec, bin) in [
            (65.0, "A", "41", "65", "01000001"),
            (0.0, "·", "00", "0", "00000000"),
            (10.0, "\\n", "0A", "10", "00001010"),
            (255.0, "·", "FF", "255", "11111111"),
            // wider than a byte: padded to whole bytes; ASCII has no character for it
            (f64::from(0x1ff), "01FF", "01FF", "511", "0000000111111111"),
            (f64::from(0x12_3456), "123456", "123456", "1193046", "000100100011010001010110"),
            // negative and fractional values stay decimals
            (-1234.0, "-1234", "-1234", "-1234", "-1234"),
            (0.125, "0.125", "0.125", "0.125", "0.125"),
        ] {
            assert_eq!(value_as(v, Ascii), ascii, "{v} ascii");
            assert_eq!(value_as(v, Hex), hex, "{v} hex");
            assert_eq!(value_as(v, Decimal), dec, "{v} decimal");
            assert_eq!(value_as(v, Binary), bin, "{v} binary");
        }
        assert_eq!(value_as(f64::NAN, Hex), "–");
        assert_eq!(value_as(f64::INFINITY, Ascii), "–");
        assert_eq!(value_as(u64::MAX as f64, Decimal), "18446744073709551616");
    }

    #[test]
    fn values_join_into_a_string() {
        use crate::types::DataFormat::{Ascii, Binary, Hex};
        let ok = [79.0, 75.0, 13.0, 10.0];
        assert_eq!(values_as(ok, Ascii), "OK\\r\\n");
        assert_eq!(values_as(ok, Hex), "4F 4B 0D 0A");
        assert_eq!(values_as([1.0, 2.0], Binary), "00000001 00000010");
        assert_eq!(values_as([], Hex), "");
    }
}
