//! Lectura y escritura de GEDCOM 5.5.1, el formato de intercambio genealógico.

use crate::{dates, trees::{Graph, Link, Media, Person, Union}};
use std::collections::{BTreeMap, HashMap, HashSet};

const MAX_PERSONS: usize = 20_000;

// ---------------------------------------------------------------- escritura

fn line(out: &mut String, level: u8, tag: &str, value: &str) {
    out.push_str(&format!("{level} {tag}"));
    if !value.is_empty() {
        out.push(' ');
        // Una "@" literal se escribe doble para no confundirla con un puntero.
        out.push_str(&value.replace(['\r', '\n'], " ").replace('@', "@@"));
    }
    out.push_str("\r\n");
}

fn pointer(out: &mut String, level: u8, tag: &str, target: &str) {
    out.push_str(&format!("{level} {tag} @{target}@\r\n"));
}

/// Texto largo: CONT marca un salto de línea; CONC, la continuación de la misma línea.
fn long_text(out: &mut String, level: u8, tag: &str, text: &str) {
    for (i, paragraph) in text.replace("\r\n", "\n").split('\n').enumerate() {
        let chars: Vec<char> = paragraph.chars().collect();
        let mut chunks = Vec::new();
        let mut start = 0;
        while chars.len() - start > 200 {
            let mut end = start + 200;
            // No cortar junto a un espacio: algunos lectores lo recortan.
            while end > start + 1 && (chars[end] == ' ' || chars[end - 1] == ' ') { end -= 1; }
            chunks.push(chars[start..end].iter().collect::<String>());
            start = end;
        }
        chunks.push(chars[start..].iter().collect());
        for (j, c) in chunks.iter().enumerate() {
            match (i, j) {
                (0, 0) => line(out, level, tag, c),
                (_, 0) => line(out, level + 1, "CONT", c),
                _ => line(out, level + 1, "CONC", c),
            }
        }
    }
}

fn event(out: &mut String, tag: &str, date: &str, place: &str, happened: bool) {
    if date.is_empty() && place.is_empty() {
        if happened { line(out, 1, tag, "Y"); }
        return;
    }
    line(out, 1, tag, "");
    if !date.is_empty() { line(out, 2, "DATE", date); }
    if !place.is_empty() { line(out, 2, "PLAC", place); }
}

fn object(out: &mut String, m: &Media) {
    let form = match m.mime.as_str() { "image/jpeg" => "jpg", "image/png" => "png", "image/gif" => "gif", "image/webp" => "webp", _ => "pdf" };
    line(out, 1, "OBJE", "");
    line(out, 2, "FILE", &format!("media/{}", m.stored_name));
    line(out, 3, "FORM", form);
    if !m.title.is_empty() { line(out, 2, "TITL", &m.title); }
    line(out, 2, "_KIND", &m.kind);
}

#[derive(Default)]
struct Family { parents: Vec<i64>, union: Option<usize>, children: Vec<i64> }

pub fn write(g: &Graph, with_media: bool) -> String {
    let sex: HashMap<i64, &str> = g.persons.iter().map(|p| (p.id, p.sex.as_str())).collect();
    let mut families: Vec<Family> = g.unions.iter().enumerate()
        .map(|(i, u)| Family { parents: vec![u.partner_a, u.partner_b], union: Some(i), children: vec![] }).collect();

    // Los hijos se agrupan por (progenitores, tipo de filiación).
    let mut by_child: BTreeMap<(i64, &str), Vec<i64>> = BTreeMap::new();
    for l in &g.links { by_child.entry((l.child_id, l.kind.as_str())).or_default().push(l.parent_id); }
    let mut famc: HashMap<i64, Vec<(usize, bool)>> = HashMap::new();
    for ((child, kind), parents) in by_child {
        for pair in parents.chunks(2) {
            let same = |f: &Family| f.parents.len() == pair.len() && pair.iter().all(|p| f.parents.contains(p));
            let index = families.iter().position(same).unwrap_or_else(|| {
                families.push(Family { parents: pair.to_vec(), ..Default::default() });
                families.len() - 1
            });
            families[index].children.push(child);
            famc.entry(child).or_default().push((index, kind == "adopted"));
        }
    }

    let mut out = String::new();
    line(&mut out, 0, "HEAD", "");
    line(&mut out, 1, "SOUR", "ARBOL");
    pointer(&mut out, 1, "SUBM", "U1");
    line(&mut out, 1, "GEDC", "");
    line(&mut out, 2, "VERS", "5.5.1");
    line(&mut out, 2, "FORM", "LINEAGE-LINKED");
    line(&mut out, 1, "CHAR", "UTF-8");
    out.push_str("0 @U1@ SUBM\r\n1 NAME Arbol\r\n");

    for p in &g.persons {
        out.push_str(&format!("0 @I{}@ INDI\r\n", p.id));
        line(&mut out, 1, "NAME", &format!("{} /{}/", p.given_name.replace('/', "-"), p.surname.replace('/', "-")));
        line(&mut out, 1, "SEX", &p.sex);
        event(&mut out, "BIRT", &p.birth_date, &p.birth_place, false);
        event(&mut out, "DEAT", &p.death_date, &p.death_place, p.deceased);
        if !p.notes.is_empty() { long_text(&mut out, 1, "NOTE", &p.notes); }
        for &(f, adopted) in famc.get(&p.id).into_iter().flatten() {
            pointer(&mut out, 1, "FAMC", &format!("F{}", f + 1));
            if adopted { line(&mut out, 2, "PEDI", "adopted"); }
        }
        for (f, fam) in families.iter().enumerate() {
            if fam.parents.contains(&p.id) { pointer(&mut out, 1, "FAMS", &format!("F{}", f + 1)); }
        }
        if with_media { g.media.iter().filter(|m| m.person_id == Some(p.id)).for_each(|m| object(&mut out, m)); }
    }

    for (f, fam) in families.iter().enumerate() {
        out.push_str(&format!("0 @F{}@ FAM\r\n", f + 1));
        // HUSB/WIFE son dos huecos fijos en GEDCOM; en parejas del mismo sexo se usan ambos.
        let mut parents = fam.parents.clone();
        parents.sort_by_key(|p| match sex.get(p) { Some(&"M") => 0, Some(&"F") => 2, _ => 1 });
        for (i, p) in parents.iter().enumerate() {
            let tag = if parents.len() == 1 { if sex.get(p) == Some(&"F") { "WIFE" } else { "HUSB" } }
                      else if i == 0 { "HUSB" } else { "WIFE" };
            pointer(&mut out, 1, tag, &format!("I{p}"));
        }
        for c in &fam.children { pointer(&mut out, 1, "CHIL", &format!("I{c}")); }
        match fam.union.map(|i| &g.unions[i]) {
            Some(u) => {
                event(&mut out, "MARR", &u.marriage_date, &u.marriage_place, u.married);
                if !u.notes.is_empty() { long_text(&mut out, 1, "NOTE", &u.notes); }
                if with_media { g.media.iter().filter(|m| m.union_id == Some(u.id)).for_each(|m| object(&mut out, m)); }
            }
            // Progenitores sin relación de pareja registrada.
            None if parents.len() == 2 => line(&mut out, 1, "_NOUNION", "Y"),
            None => {}
        }
    }
    line(&mut out, 0, "TRLR", "");
    out
}

// ---------------------------------------------------------------- lectura

#[derive(Default)]
struct Node { tag: String, id: String, value: String, children: Vec<Node> }

impl Node {
    fn child(&self, tag: &str) -> Option<&Node> { self.children.iter().find(|c| c.tag == tag) }
    fn all<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a Node> { self.children.iter().filter(move |c| c.tag == tag) }
    fn value_of(&self, tag: &str) -> &str { self.child(tag).map_or("", |c| c.value.trim()) }
    fn text(&self) -> String {
        let mut t = self.value.clone();
        for c in &self.children {
            if c.tag == "CONT" { t.push('\n'); t.push_str(&c.value); }
            if c.tag == "CONC" { t.push_str(&c.value); }
        }
        t
    }
}

pub fn decode(bytes: &[u8], warnings: &mut Vec<String>) -> String {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        return encoding.decode(bytes).0.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => {
            warnings.push("El archivo no está en UTF-8; se ha leído como Windows-1252. Revisa los acentos (ANSEL no se admite).".into());
            encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned()
        }
    }
}

fn records(text: &str) -> Result<Vec<Node>, String> {
    let mut roots: Vec<Node> = Vec::new();
    let mut stack: Vec<usize> = Vec::new(); // posición del nodo abierto en cada nivel
    for (number, raw) in text.split(['\n', '\r']).enumerate() {
        let raw = raw.trim_start_matches(['\u{feff}', ' ', '\t']);
        if raw.is_empty() { continue; }
        let bad = || format!("Línea GEDCOM no válida (línea {})", number + 1);
        let (level, rest) = raw.split_once(' ').ok_or_else(bad)?;
        let level: usize = level.parse().map_err(|_| bad())?;
        if level > stack.len() || level > 30 { return Err(bad()); }
        let (first, after) = rest.split_once(' ').unwrap_or((rest, ""));
        let (id, tag, value) = if first.len() > 2 && first.starts_with('@') && first.ends_with('@') {
            let (tag, value) = after.split_once(' ').unwrap_or((after, ""));
            (first.trim_matches('@'), tag, value)
        } else {
            ("", first, after)
        };
        let node = Node { tag: tag.trim().to_uppercase(), id: id.to_string(), value: value.replace("@@", "@"), children: vec![] };
        stack.truncate(level);
        let mut siblings = &mut roots;
        for &i in &stack { siblings = &mut siblings[i].children; }
        siblings.push(node);
        stack.push(siblings.len() - 1);
    }
    if !roots.first().is_some_and(|n| n.tag == "HEAD") { return Err("No parece un archivo GEDCOM (falta la cabecera)".into()); }
    Ok(roots)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Owner { Person(usize), Union(usize) }

pub struct MediaRef { pub owner: Owner, pub path: String, pub title: String, pub kind: String }

/// Árbol leído de un archivo. Los `id` son índices locales (posición en `persons`).
pub struct Parsed {
    pub persons: Vec<Person>,
    pub links: Vec<Link>,
    pub unions: Vec<Union>,
    pub media: Vec<MediaRef>,
    pub warnings: Vec<String>,
}

fn clip(value: &str, max: usize, clipped: &mut usize) -> String {
    let v = value.trim();
    if v.chars().count() > max { *clipped += 1; return v.chars().take(max).collect(); }
    v.to_string()
}

fn ged_date(value: &str) -> String {
    let v = value.trim();
    if let Some(d) = dates::parse(v) { return d; }
    if v.starts_with('(') || ["BET ", "FROM ", "TO ", "CAL ", "EST ", "INT "].iter().any(|p| v.starts_with(p)) {
        return v.chars().take(60).collect();
    }
    // Fecha que no se entiende: se conserva como "frase de fecha" GEDCOM.
    format!("({})", v.chars().take(58).collect::<String>())
}

fn note_text(node: &Node, notes: &HashMap<&str, &Node>) -> String {
    node.all("NOTE").map(|n| {
        let target = n.value.trim();
        if target.len() > 2 && target.starts_with('@') && target.ends_with('@') {
            notes.get(target.trim_matches('@')).map_or_else(String::new, |r| r.text())
        } else {
            n.text()
        }
    }).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n")
}

fn collect_media(node: &Node, owner: Owner, default_kind: &str, objects: &HashMap<&str, &Node>, out: &mut Vec<MediaRef>) {
    let events = node.children.iter().filter(|c| ["BIRT", "MARR", "DEAT"].contains(&c.tag.as_str()));
    let nested = events.flat_map(|e| e.all("OBJE").map(move |o| (o, Some(e.tag.as_str()))));
    for (obj, event) in node.all("OBJE").map(|o| (o, None)).chain(nested) {
        let record = objects.get(obj.value.trim().trim_matches('@')).copied().unwrap_or(obj);
        for file in record.all("FILE") {
            let title = [record.value_of("TITL"), obj.value_of("TITL"), file.value_of("TITL")].into_iter().find(|t| !t.is_empty()).unwrap_or("");
            let kind = match (record.value_of("_KIND"), event) {
                (k @ ("photo" | "birth_cert" | "marriage_cert" | "death_cert" | "other"), _) => k,
                (_, Some("BIRT")) => "birth_cert",
                (_, Some("MARR")) => "marriage_cert",
                (_, Some("DEAT")) => "death_cert",
                _ => default_kind,
            };
            out.push(MediaRef { owner, path: file.value.trim().to_string(), title: title.chars().take(255).collect(), kind: kind.into() });
        }
    }
}

pub fn parse(text: &str, mut warnings: Vec<String>) -> Result<Parsed, String> {
    let roots = records(text)?;
    let of_type = |tag: &'static str| roots.iter().filter(move |n| n.tag == tag);
    let by_id = |tag: &'static str| -> HashMap<&str, &Node> { of_type(tag).map(|n| (n.id.as_str(), n)).collect() };
    let (notes, objects) = (by_id("NOTE"), by_id("OBJE"));

    let (mut persons, mut unions, mut media) = (Vec::new(), Vec::new(), Vec::new());
    let mut index: HashMap<&str, usize> = HashMap::new();
    let mut ignored: BTreeMap<&str, usize> = BTreeMap::new();
    let mut clipped = 0;

    for r in of_type("INDI") {
        if persons.len() >= MAX_PERSONS { return Err(format!("El archivo supera las {MAX_PERSONS} personas")); }
        let i = persons.len();
        index.insert(&r.id, i);
        let name = r.child("NAME");
        let raw = name.map_or("", |n| n.value.as_str());
        let mut parts = raw.splitn(3, '/');
        let (mut given, mut surname) = (parts.next().unwrap_or("").trim().to_string(), parts.next().unwrap_or("").trim().to_string());
        let suffix = parts.next().unwrap_or("").trim();
        if !suffix.is_empty() { surname = format!("{surname} {suffix}"); }
        if let Some(n) = name {
            if given.is_empty() { given = n.value_of("GIVN").into(); }
            if surname.is_empty() { surname = n.value_of("SURN").into(); }
        }
        let (birth, death) = (r.child("BIRT"), r.child("DEAT"));
        let field = |e: Option<&Node>, tag: &str| e.map_or("", |e| e.value_of(tag)).to_string();
        let birth_date = field(birth, "DATE");
        let death_date = field(death, "DATE");
        persons.push(Person {
            id: i as i64,
            given_name: clip(&given, 150, &mut clipped),
            surname: clip(&surname, 150, &mut clipped),
            sex: match r.value_of("SEX") { "M" => "M", "F" => "F", _ => "U" }.into(),
            birth_date: if birth_date.is_empty() { birth_date } else { ged_date(&birth_date) },
            birth_place: clip(&field(birth, "PLAC"), 255, &mut clipped),
            deceased: death.is_some_and(|d| d.value.trim() != "N"),
            death_date: if death_date.is_empty() { death_date } else { ged_date(&death_date) },
            death_place: clip(&field(death, "PLAC"), 255, &mut clipped),
            notes: clip(&note_text(r, &notes), 10_000, &mut clipped),
        });
        for c in &r.children {
            if !["NAME", "SEX", "BIRT", "DEAT", "NOTE", "FAMC", "FAMS", "OBJE", "CHAN"].contains(&c.tag.as_str()) {
                *ignored.entry(c.tag.as_str()).or_default() += 1;
            }
        }
        collect_media(r, Owner::Person(i), "photo", &objects, &mut media);
    }

    let mut adopted: HashSet<(usize, &str)> = HashSet::new();
    for r in of_type("INDI") {
        for f in r.all("FAMC") {
            if ["adopted", "foster"].contains(&f.value_of("PEDI").to_lowercase().as_str()) {
                adopted.insert((index[r.id.as_str()], f.value.trim().trim_matches('@')));
            }
        }
    }

    let mut links: BTreeMap<(usize, usize), bool> = BTreeMap::new(); // (progenitor, hijo) -> biológico
    let mut broken = 0;
    for r in of_type("FAM") {
        let mut person = |n: &Node| {
            let found = index.get(n.value.trim().trim_matches('@')).copied();
            if found.is_none() { broken += 1; }
            found
        };
        let parents: Vec<usize> = r.children.iter().filter(|c| c.tag == "HUSB" || c.tag == "WIFE").filter_map(&mut person).collect();
        let children: Vec<usize> = r.all("CHIL").filter_map(&mut person).collect();
        for &c in &children {
            let biological = !adopted.contains(&(c, r.id.as_str()));
            for &p in &parents {
                if p != c { *links.entry((p, c)).or_insert(false) |= biological; } else { broken += 1; }
            }
        }
        if parents.len() >= 2 && parents[0] != parents[1] && r.child("_NOUNION").is_none() {
            let marr = r.child("MARR");
            let date = marr.map_or("", |m| m.value_of("DATE"));
            let u = unions.len();
            unions.push(Union {
                id: u as i64,
                partner_a: parents[0] as i64,
                partner_b: parents[1] as i64,
                married: marr.is_some_and(|m| m.value.trim() != "N"),
                marriage_date: if date.is_empty() { String::new() } else { ged_date(date) },
                marriage_place: clip(marr.map_or("", |m| m.value_of("PLAC")), 255, &mut clipped),
                notes: clip(&note_text(r, &notes), 10_000, &mut clipped),
            });
            collect_media(r, Owner::Union(u), "marriage_cert", &objects, &mut media);
        }
        for c in &r.children {
            if !["HUSB", "WIFE", "CHIL", "MARR", "NOTE", "OBJE", "CHAN", "_NOUNION"].contains(&c.tag.as_str()) {
                *ignored.entry(c.tag.as_str()).or_default() += 1;
            }
        }
    }

    let mut birth_count: HashMap<usize, u32> = HashMap::new();
    let mut extra = 0;
    let links: Vec<Link> = links.into_iter().filter_map(|((p, c), biological)| {
        if biological {
            let n = birth_count.entry(c).or_default();
            *n += 1;
            if *n > 2 { extra += 1; return None; }
        }
        Some(Link { parent_id: p as i64, child_id: c as i64, kind: if biological { "birth" } else { "adopted" }.into() })
    }).collect();

    let ids: Vec<i64> = persons.iter().map(|p| p.id).collect();
    let pairs: Vec<(i64, i64)> = links.iter().map(|l| (l.parent_id, l.child_id)).collect();
    crate::kinship::ranks(&ids, &pairs)?;

    if extra > 0 { warnings.push(format!("{extra} vínculos omitidos: había más de dos progenitores biológicos.")); }
    if broken > 0 { warnings.push(format!("{broken} referencias rotas omitidas.")); }
    if clipped > 0 { warnings.push(format!("{clipped} textos demasiado largos se han recortado.")); }
    if !ignored.is_empty() {
        let list: Vec<String> = ignored.iter().map(|(t, n)| format!("{t} ({n})")).collect();
        warnings.push(format!("Datos no admitidos por esta aplicación y no importados: {}.", list.join(", ")));
    }
    Ok(Parsed { persons, links, unions, media, warnings })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(id: i64, name: &str, sex: &str) -> Person {
        Person { id, given_name: name.into(), surname: "Pérez".into(), sex: sex.into(), birth_date: "ABT 1890".into(),
                 birth_place: "Málaga".into(), deceased: id == 1, death_date: String::new(), death_place: String::new(), notes: String::new() }
    }
    fn link(p: i64, c: i64, kind: &str) -> Link { Link { parent_id: p, child_id: c, kind: kind.into() } }

    #[test]
    fn round_trip_with_incest_and_adoption() {
        let mut persons = vec![person(1, "Juan", "M"), person(2, "Ana", "F"), person(3, "Eva", "F"), person(4, "Luis", "M"), person(5, "Sol", "F")];
        persons[0].notes = format!("correo a@b.es\n\n{}", "palabra ".repeat(100).trim());
        // Eva es hija de Juan y Ana; Luis es hijo de Juan y Eva; Sol es adoptada por Ana.
        let g = Graph {
            persons,
            links: vec![link(1, 3, "birth"), link(2, 3, "birth"), link(1, 4, "birth"), link(3, 4, "birth"), link(2, 5, "adopted")],
            unions: vec![Union { id: 9, partner_a: 1, partner_b: 2, married: true, marriage_date: "3 JUN 1910".into(),
                                 marriage_place: "Sevilla".into(), notes: String::new() }],
            media: vec![],
        };
        let back = parse(&write(&g, false), vec![]).unwrap();
        assert!(back.warnings.is_empty(), "{:?}", back.warnings);
        assert_eq!(back.persons.len(), 5);
        assert_eq!(back.persons[0].notes, g.persons[0].notes);
        assert!(back.persons[0].deceased && !back.persons[1].deceased);
        let mut got: Vec<(i64, i64, String)> = back.links.iter().map(|l| (l.parent_id + 1, l.child_id + 1, l.kind.clone())).collect();
        let mut want: Vec<(i64, i64, String)> = g.links.iter().map(|l| (l.parent_id, l.child_id, l.kind.clone())).collect();
        got.sort();
        want.sort();
        assert_eq!(got, want);
        // Juan y Eva tienen un hijo sin figurar como pareja: no se inventa una unión.
        assert_eq!(back.unions.len(), 1);
        assert_eq!(back.unions[0].marriage_date, "3 JUN 1910");
    }

    #[test]
    fn rejects_garbage_and_cycles() {
        assert!(parse("hola mundo", vec![]).is_err());
        let cycle = "0 HEAD\n0 @A@ INDI\n0 @B@ INDI\n0 @F@ FAM\n1 HUSB @A@\n1 CHIL @B@\n0 @G@ FAM\n1 HUSB @B@\n1 CHIL @A@\n0 TRLR\n";
        assert!(parse(cycle, vec![]).is_err());
    }
}
