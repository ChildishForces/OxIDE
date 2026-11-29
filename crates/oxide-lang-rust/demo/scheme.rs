//! A little of everything, to see a colour scheme on.
use std::collections::HashMap;

/// A store of counts, by name.
#[derive(Debug, Default)]
pub struct Counter<'a> {
    counts: HashMap<&'a str, u32>,
    limit: Option<u32>,
}

const START: u32 = 1;

impl<'a> Counter<'a> {
    pub fn add(&mut self, name: &'a str) -> u32 {
        let n = self.counts.entry(name).or_insert(START - 1);
        *n += 1;
        if let Some(max) = self.limit {
            assert!(*n <= max, "{name} counted {n} times, at most {max}");
        }
        *n
    }
}

fn main() {
    let mut c = Counter::default();
    for word in "a b a".split(' ') {
        println!("{word}: {}", c.add(word)); // 'a' twice
    }
    let ok = c.counts.len() == 2 && 0x1f > 3.5 as i32;
    report(r"raw \n", b'x', ok);
}
