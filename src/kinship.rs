//! Consanguinidad sobre el grafo de filiación biológica.

use std::collections::{HashMap, HashSet};

pub const MAX_GENERATIONS: u32 = 200;

/// Generación de cada persona (0 = sin progenitores conocidos).
/// Error si alguien es antepasado de sí mismo o hay demasiadas generaciones.
pub fn ranks(ids: &[i64], links: &[(i64, i64)]) -> Result<HashMap<i64, u32>, &'static str> {
    let mut children: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut pending: HashMap<i64, u32> = ids.iter().map(|&i| (i, 0)).collect();
    for &(p, c) in links {
        children.entry(p).or_default().push(c);
        *pending.entry(c).or_default() += 1;
        pending.entry(p).or_default(); // aunque no venga en `ids`
    }
    let mut rank: HashMap<i64, u32> = pending.keys().map(|&i| (i, 0)).collect();
    let mut queue: Vec<i64> = pending.iter().filter(|(_, &n)| n == 0).map(|(&i, _)| i).collect();
    let mut done = 0;
    while let Some(p) = queue.pop() {
        done += 1;
        for &c in children.get(&p).into_iter().flatten() {
            let r = rank[&p] + 1;
            if r >= MAX_GENERATIONS { return Err("Demasiadas generaciones encadenadas"); }
            if r > rank[&c] { rank.insert(c, r); }
            let n = pending.get_mut(&c).unwrap();
            *n -= 1;
            if *n == 0 { queue.push(c); }
        }
    }
    if done != pending.len() {
        return Err("Parentesco imposible: una persona sería antepasado de sí misma");
    }
    Ok(rank)
}

pub struct Kinship {
    parents: HashMap<i64, Vec<i64>>,
    rank: HashMap<i64, u32>,
    memo: HashMap<(i64, i64), f64>,
}

impl Kinship {
    pub fn new(ids: &[i64], birth_links: &[(i64, i64)]) -> Result<Self, &'static str> {
        let mut parents: HashMap<i64, Vec<i64>> = HashMap::new();
        for &(p, c) in birth_links { parents.entry(c).or_default().push(p); }
        Ok(Self { parents, rank: ranks(ids, birth_links)?, memo: HashMap::new() })
    }

    /// Coeficiente de parentesco. El de un hijo de `a` y `b` como consanguinidad (F).
    pub fn coefficient(&mut self, a: i64, b: i64) -> f64 {
        let key = (a.min(b), a.max(b));
        if let Some(&v) = self.memo.get(&key) { return v; }
        let value = if a == b {
            let p = self.parents.get(&a).cloned().unwrap_or_default();
            let f = if p.len() == 2 { self.coefficient(p[0], p[1]) } else { 0.0 };
            0.5 * (1.0 + f)
        } else {
            // Se sube por la persona de generación más baja: nunca es antepasado de la otra.
            let (young, old) = if self.rank.get(&a) >= self.rank.get(&b) { (a, b) } else { (b, a) };
            let p = self.parents.get(&young).cloned().unwrap_or_default();
            p.into_iter().map(|p| 0.5 * self.coefficient(p, old)).sum()
        };
        self.memo.insert(key, value);
        value
    }

    fn ancestors(&self, x: i64) -> HashMap<i64, u32> {
        let mut dist = HashMap::from([(x, 0)]);
        let mut frontier = vec![x];
        let mut d = 0;
        while !frontier.is_empty() {
            d += 1;
            let mut next = Vec::new();
            for n in frontier {
                for &p in self.parents.get(&n).into_iter().flatten() {
                    dist.entry(p).or_insert_with(|| { next.push(p); d });
                }
            }
            frontier = next;
        }
        dist
    }

    /// Nombre del vínculo de sangre entre dos personas, o `None` si no lo hay.
    pub fn describe(&self, a: i64, b: i64) -> Option<&'static str> {
        let (x, y) = (self.ancestors(a), self.ancestors(b));
        if let Some(&d) = x.get(&b).or_else(|| y.get(&a)) {
            return Some(match d { 1 => "progenitor e hijo/a", 2 => "abuelo/a y nieto/a", _ => "ascendiente y descendiente" });
        }
        let common: HashSet<i64> = x.keys().filter(|k| y.contains_key(k)).copied().collect();
        let (i, j) = common.iter().map(|k| (x[k], y[k])).min_by_key(|(i, j)| (i + j, *i.min(j)))?;
        Some(match (i.min(j), i.max(j)) {
            (1, 1) => if common.iter().filter(|k| x[*k] == 1 && y[*k] == 1).count() >= 2 { "hermanos" } else { "medio hermanos" },
            (1, 2) => "tío/a y sobrino/a",
            (2, 2) => "primos hermanos",
            _ => "parientes consanguíneos",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kin(links: &[(i64, i64)]) -> Kinship {
        let ids: Vec<i64> = (1..=12).collect();
        Kinship::new(&ids, links).unwrap()
    }

    #[test]
    fn known_coefficients() {
        // 1 y 2 tienen a 3 y 4
        let sibs = [(1, 3), (2, 3), (1, 4), (2, 4)];
        let mut k = kin(&sibs);
        assert_eq!(k.coefficient(3, 4), 0.25);
        assert_eq!(k.describe(3, 4), Some("hermanos"));
        assert_eq!(k.coefficient(1, 3), 0.25);
        assert_eq!(k.describe(1, 3), Some("progenitor e hijo/a"));
        assert_eq!(k.coefficient(1, 2), 0.0);
        assert_eq!(k.describe(1, 2), None);

        let mut half = kin(&[(1, 3), (1, 4)]);
        assert_eq!(half.coefficient(3, 4), 0.125);
        assert_eq!(half.describe(3, 4), Some("medio hermanos"));

        let mut cousins = kin(&[(1, 3), (2, 3), (1, 4), (2, 4), (3, 7), (5, 7), (4, 8), (6, 8)]);
        assert_eq!(cousins.coefficient(7, 8), 0.0625);
        assert_eq!(cousins.describe(7, 8), Some("primos hermanos"));
        assert_eq!(cousins.describe(3, 8), Some("tío/a y sobrino/a"));
    }

    #[test]
    fn child_of_father_and_daughter_is_valid_but_cycles_are_not() {
        assert!(ranks(&[1, 2, 3, 4], &[(1, 3), (2, 3), (1, 4), (3, 4)]).is_ok());
        assert!(ranks(&[1, 2], &[(1, 2), (2, 1)]).is_err());
        assert!(ranks(&[1], &[(1, 1)]).is_err());
        assert!(ranks(&[], &[(1, 3), (2, 3)]).is_ok()); // sin lista de personas
    }
}
