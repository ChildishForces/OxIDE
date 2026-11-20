//! Deterministic synthetic workspace: `files` files of Rust-like code where
//! functions call functions in other files, plus a sprinkling of calls to
//! names that don't exist (the diagnostics).

pub const FNS_PER_FILE: usize = 25;

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
}

pub fn fn_name(file: usize, i: usize) -> String {
    format!("f{file}_{i}")
}

/// Body of function `i` in `file`: ~18 lines with calls into random files.
pub fn fn_body(rng: &mut Rng, files: usize) -> String {
    let mut s = String::new();
    s.push_str("    let mut acc = Vec::with_capacity(16);\n");
    for k in 0..16 {
        let (tf, ti) = (rng.below(files), rng.below(FNS_PER_FILE));
        let callee = if rng.below(200) == 0 {
            format!("missing_{}", rng.below(1000))
        } else {
            fn_name(tf, ti)
        };
        match k % 4 {
            0 => s.push_str(&format!("    acc.push({callee}(input, {k}));\n")),
            1 => s.push_str(&format!(
                "    let v{k} = {callee}(input, limit).iter().map(|x| x * 2).sum::<u32>();\n"
            )),
            2 => s.push_str(&format!(
                "    // note: {callee} is called for side effects\n    {callee}(input, 0);\n"
            )),
            _ => s.push_str(&format!(
                "    if acc.len() > {k} {{ println!(\"{{}}\", {callee}(input, acc.len())); }}\n"
            )),
        }
    }
    s.push_str("    acc\n");
    s
}

pub fn generate(files: usize) -> Vec<(String, String)> {
    let mut rng = Rng::new(0x5eed);
    (0..files)
        .map(|f| {
            let mut text = format!("//! Module {f}\n\nuse crate::prelude::*;\n\n");
            for i in 0..FNS_PER_FILE {
                text.push_str(&format!(
                    "/// Documentation for {}.\npub fn {}(input: &[u8], limit: usize) -> Vec<u32> {{\n",
                    fn_name(f, i),
                    fn_name(f, i)
                ));
                text.push_str(&fn_body(&mut rng, files));
                text.push_str("}\n\n");
            }
            (format!("src/m{f}.rs"), text)
        })
        .collect()
}
