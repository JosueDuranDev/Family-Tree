//! Las fechas se guardan en formato GEDCOM ("12 MAY 1890", "ABT 1890"), que
//! admite fechas parciales o aproximadas, habituales en genealogía.

const MONTHS: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

const PREFIXES: [(&str, &str); 14] = [
    ("abt ", "ABT"), ("h. ", "ABT"), ("c. ", "ABT"), ("ca. ", "ABT"), ("hacia ", "ABT"), ("aprox. ", "ABT"), ("aprox ", "ABT"),
    ("bef ", "BEF"), ("antes de ", "BEF"), ("antes ", "BEF"),
    ("aft ", "AFT"), ("después de ", "AFT"), ("despues de ", "AFT"), ("después ", "AFT"),
];

/// Convierte lo que escribe el usuario a GEDCOM. `None` si no se entiende.
pub fn parse(input: &str) -> Option<String> {
    let s = input.trim().to_lowercase();
    if s.is_empty() { return Some(String::new()); }
    for (p, tag) in PREFIXES {
        if let Some(rest) = s.strip_prefix(p) {
            return exact(rest).map(|d| format!("{tag} {d}"));
        }
    }
    exact(&s)
}

fn exact(s: &str) -> Option<String> {
    let parts: Vec<&str> = s.split(['/', '-', ' ', '.']).filter(|p| !p.is_empty()).collect();
    let num = |p: &str| p.parse::<u32>().ok();
    let month = |p: &str| match num(p) {
        Some(n) => (1..=12).contains(&n).then_some(n),
        None => MONTHS.iter().position(|m| m.eq_ignore_ascii_case(p)).map(|i| i as u32 + 1),
    };
    let (d, m, y) = match parts[..] {
        [y] => (None, None, num(y)?),
        [a, b] if a.len() == 4 => (None, Some(month(b)?), num(a)?),
        [m, y] => (None, Some(month(m)?), num(y)?),
        [y, m, d] if y.len() == 4 => (Some(num(d)?), Some(month(m)?), num(y)?),
        [d, m, y] => (Some(num(d)?), Some(month(m)?), num(y)?),
        _ => return None,
    };
    if !(100..=9999).contains(&y) { return None; }
    if let (Some(d), Some(m)) = (d, m) {
        let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
        let max = match m { 2 => if leap { 29 } else { 28 }, 4 | 6 | 9 | 11 => 30, _ => 31 };
        if d == 0 || d > max { return None; }
    }
    let mut out = Vec::new();
    if let Some(d) = d { out.push(d.to_string()); }
    if let Some(m) = m { out.push(MONTHS[m as usize - 1].to_string()); }
    out.push(y.to_string());
    Some(out.join(" "))
}

/// GEDCOM a texto en español. Lo que no reconoce (p. ej. "BET ... AND ...") lo deja igual.
pub fn display(ged: &str) -> String {
    let (prefix, rest) = match ged.split_once(' ') {
        Some(("ABT", r)) => ("h. ", r),
        Some(("BEF", r)) => ("antes de ", r),
        Some(("AFT", r)) => ("después de ", r),
        _ => ("", ged),
    };
    let parts: Vec<&str> = rest.split(' ').collect();
    let month = |p: &str| MONTHS.iter().position(|m| *m == p).map(|i| i + 1);
    let body = match parts[..] {
        [d, m, y] => month(m).and_then(|m| d.parse::<u32>().ok().map(|d| format!("{d:02}/{m:02}/{y}"))),
        [m, y] => month(m).map(|m| format!("{m:02}/{y}")),
        [y] => y.parse::<u32>().ok().map(|_| y.to_string()),
        _ => None,
    };
    body.map_or_else(|| ged.to_string(), |b| format!("{prefix}{b}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_and_displays() {
        assert_eq!(parse("12/05/1890").unwrap(), "12 MAY 1890");
        assert_eq!(parse("1890-05-12").unwrap(), "12 MAY 1890");
        assert_eq!(parse("05/1890").unwrap(), "MAY 1890");
        assert_eq!(parse("h. 1890").unwrap(), "ABT 1890");
        assert_eq!(parse("31/02/1890"), None);
        assert_eq!(parse("ayer"), None);
        assert_eq!(display("12 MAY 1890"), "12/05/1890");
        assert_eq!(display("BEF 1900"), "antes de 1900");
        assert_eq!(display("BET 1890 AND 1900"), "BET 1890 AND 1900");
    }
}
