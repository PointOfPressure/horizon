//! Text as Gson writes it: Java's Float.toString and Double.toString for numbers, Gson's escaping for strings.

/// Java's text for a float (`Float.toString`, JDK 19 and later: the shortest decimal that rounds to it).
pub fn java_float(f: f32) -> String {
    if f.is_nan() {
        return "NaN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }
    java_decimal(
        f == 0.0,
        f.is_sign_negative(),
        &format!("{:e}", f.abs()),
        f64::from(f.abs()),
    )
}

/// Java's text for a double (`Double.toString`).
pub fn java_double(d: f64) -> String {
    if d.is_nan() {
        return "NaN".into();
    }
    if d.is_infinite() {
        return if d > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }
    java_decimal(
        d == 0.0,
        d.is_sign_negative(),
        &format!("{:e}", d.abs()),
        d.abs(),
    )
}

/// From Rust's shortest scientific form (`1.5625e-4`): plain notation for 10^-3 <= x < 10^7, else `d.dddE-n`,
/// always with a digit after the point.
fn java_decimal(zero: bool, negative: bool, sci: &str, magnitude: f64) -> String {
    let sign = if negative { "-" } else { "" };
    if zero {
        return format!("{sign}0.0");
    }
    let (mantissa, exp) = sci.split_once('e').unwrap_or((sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(|c| c.is_ascii_digit()).collect();
    if (1e-3..1e7).contains(&magnitude) {
        let point = exp + 1;
        let text = if point <= 0 {
            format!("0.{}{digits}", "0".repeat((-point) as usize))
        } else if point as usize >= digits.len() {
            format!("{digits}{}.0", "0".repeat(point as usize - digits.len()))
        } else {
            format!(
                "{}.{}",
                &digits[..point as usize],
                &digits[point as usize..]
            )
        };
        format!("{sign}{text}")
    } else {
        let rest = if digits.len() > 1 { &digits[1..] } else { "0" };
        format!("{sign}{}.{rest}E{exp}", &digits[..1])
    }
}

/// A JSON string as Gson writes it (HTML-safe by default).
pub fn json_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '<' | '>' | '&' | '=' | '\'' | '\u{2028}' | '\u{2029}' => {
                out.push_str(&format!("\\u{:04x}", c as u32))
            }
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    // Values Java prints, from Float.toString and Double.toString on JDK 25.
    #[test]
    fn floats_print_as_java_does() {
        for (f, text) in [
            (0.0f32, "0.0"),
            (-0.0, "-0.0"),
            (1.0, "1.0"),
            (-8.0, "-8.0"),
            (0.3125, "0.3125"),
            (-3.99, "-3.99"),
            (1.5625e-4, "1.5625E-4"),
            (0.001, "0.001"),
            (1e7, "1.0E7"),
            (9_999_999.0, "9999999.0"),
            (123_456.79, "123456.79"),
            (-5.510_910_7e-16, "-5.5109107E-16"),
            (std::f32::consts::PI, "3.1415927"),
        ] {
            assert_eq!(java_float(f), text, "{f:?}");
        }
        assert_eq!(
            java_double(0.017_453_292_519_943_295),
            "0.017453292519943295"
        );
        assert_eq!(java_double(1e-5), "1.0E-5");
        assert_eq!(java_double(100.0), "100.0");
    }

    #[test]
    fn strings_escape_as_gson_does() {
        let mut out = String::new();
        json_string(&mut out, "a\"b\\c<d>&='\n");
        assert_eq!(out, r#""a\"b\\c\u003cd\u003e\u0026\u003d\u0027\n""#);
    }
}
