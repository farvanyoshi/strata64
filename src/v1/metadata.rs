//! Bounded metadata utilities, not instruction-execution helpers.
use crate::Result;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(u64),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}
impl Json {
    pub fn object(&self) -> Result<&BTreeMap<String, Json>> {
        if let Self::Object(o) = self {
            Ok(o)
        } else {
            Err("expected JSON object".into())
        }
    }
    pub fn array(&self) -> Result<&[Json]> {
        if let Self::Array(o) = self {
            Ok(o)
        } else {
            Err("expected JSON array".into())
        }
    }
    pub fn number(&self) -> Result<u64> {
        if let Self::Number(o) = self {
            Ok(*o)
        } else {
            Err("expected unsigned JSON integer".into())
        }
    }
    pub fn string(&self) -> Result<&str> {
        if let Self::String(o) = self {
            Ok(o)
        } else {
            Err("expected JSON string".into())
        }
    }
    pub fn boolean(&self) -> Result<bool> {
        if let Self::Bool(o) = self {
            Ok(*o)
        } else {
            Err("expected JSON boolean".into())
        }
    }
    pub fn get(&self, key: &str) -> Result<&Json> {
        self.object()?
            .get(key)
            .ok_or_else(|| format!("missing metadata field {key}"))
    }
    pub fn exact_keys(&self, keys: &[&str]) -> Result<()> {
        let o = self.object()?;
        if o.len() != keys.len() || keys.iter().any(|k| !o.contains_key(*k)) {
            Err("unknown or missing metadata fields".into())
        } else {
            Ok(())
        }
    }
    pub fn canonical(&self) -> Vec<u8> {
        let mut out = String::new();
        self.emit(&mut out);
        out.into_bytes()
    }
    fn emit(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(v) => out.push_str(if *v { "true" } else { "false" }),
            Self::Number(n) => out.push_str(&n.to_string()),
            Self::String(s) => quote(s, out),
            Self::Array(a) => {
                out.push('[');
                for (n, v) in a.iter().enumerate() {
                    if n != 0 {
                        out.push(',');
                    }
                    v.emit(out);
                }
                out.push(']');
            }
            Self::Object(o) => {
                out.push('{');
                for (n, (k, v)) in o.iter().enumerate() {
                    if n != 0 {
                        out.push(',');
                    }
                    quote(k, out);
                    out.push(':');
                    v.emit(out);
                }
                out.push('}');
            }
        }
    }
}
fn quote(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c < '\u{20}' => {
                use std::fmt::Write;
                write!(out, "\\u{:04x}", c as u32).unwrap();
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
struct Parser<'a> {
    data: &'a [u8],
    pos: usize,
    nodes: usize,
}
impl Parser<'_> {
    fn ws(&mut self) {
        while self
            .data
            .get(self.pos)
            .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
        {
            self.pos += 1;
        }
    }
    fn byte(&mut self) -> Result<u8> {
        let b = *self.data.get(self.pos).ok_or("truncated JSON")?;
        self.pos += 1;
        Ok(b)
    }
    fn literal(&mut self, s: &[u8]) -> Result<()> {
        if self.data.get(self.pos..self.pos + s.len()) != Some(s) {
            return Err("invalid JSON literal".into());
        }
        self.pos += s.len();
        Ok(())
    }
    fn hex4(&mut self) -> Result<u16> {
        let mut n = 0;
        for _ in 0..4 {
            let b = self.byte()?;
            let v = match b {
                b'0'..=b'9' => b - b'0',
                b'a'..=b'f' => b - b'a' + 10,
                b'A'..=b'F' => b - b'A' + 10,
                _ => return Err("invalid JSON Unicode escape".into()),
            };
            n = n * 16 + v as u16;
        }
        Ok(n)
    }
    fn string(&mut self) -> Result<String> {
        if self.byte()? != b'"' {
            return Err("expected JSON string".into());
        }
        let mut bytes = vec![];
        loop {
            match self.byte()? {
                b'"' => {
                    return String::from_utf8(bytes)
                        .map_err(|_| "invalid UTF-8 JSON string".into());
                }
                b'\\' => match self.byte()? {
                    b'"' => bytes.push(b'"'),
                    b'\\' => bytes.push(b'\\'),
                    b'/' => bytes.push(b'/'),
                    b'b' => bytes.push(8),
                    b'f' => bytes.push(12),
                    b'n' => bytes.push(10),
                    b'r' => bytes.push(13),
                    b't' => bytes.push(9),
                    b'u' => {
                        let first = self.hex4()?;
                        let cp = if (0xd800..=0xdbff).contains(&first) {
                            if self.byte()? != b'\\' || self.byte()? != b'u' {
                                return Err("missing low surrogate".into());
                            }
                            let second = self.hex4()?;
                            if !(0xdc00..=0xdfff).contains(&second) {
                                return Err("invalid low surrogate".into());
                            }
                            0x10000 + ((first as u32 - 0xd800) << 10) + (second as u32 - 0xdc00)
                        } else {
                            first as u32
                        };
                        let c = char::from_u32(cp).ok_or("invalid Unicode scalar")?;
                        let mut buffer = [0; 4];
                        bytes.extend_from_slice(c.encode_utf8(&mut buffer).as_bytes());
                    }
                    _ => return Err("invalid JSON string escape".into()),
                },
                0..=31 => return Err("unescaped control in JSON string".into()),
                b => bytes.push(b),
            }
        }
    }
    fn value(&mut self, depth: usize) -> Result<Json> {
        if depth > 32 || self.nodes >= 65536 {
            return Err("JSON depth/node limit".into());
        }
        self.nodes += 1;
        self.ws();
        Ok(
            match self
                .data
                .get(self.pos)
                .copied()
                .ok_or("truncated JSON value")?
            {
                b'n' => {
                    self.literal(b"null")?;
                    Json::Null
                }
                b't' => {
                    self.literal(b"true")?;
                    Json::Bool(true)
                }
                b'f' => {
                    self.literal(b"false")?;
                    Json::Bool(false)
                }
                b'"' => Json::String(self.string()?),
                b'0'..=b'9' => {
                    let start = self.pos;
                    let mut n = 0u64;
                    while let Some(b @ b'0'..=b'9') = self.data.get(self.pos).copied() {
                        n = n
                            .checked_mul(10)
                            .and_then(|n| n.checked_add((b - b'0') as u64))
                            .ok_or("JSON integer overflow")?;
                        self.pos += 1;
                    }
                    if self.pos - start > 1 && self.data[start] == b'0' {
                        return Err("leading-zero JSON integer".into());
                    }
                    Json::Number(n)
                }
                b'[' => {
                    self.pos += 1;
                    self.ws();
                    let mut a = vec![];
                    if self.data.get(self.pos) == Some(&b']') {
                        self.pos += 1;
                    } else {
                        loop {
                            a.push(self.value(depth + 1)?);
                            self.ws();
                            match self.byte()? {
                                b']' => break,
                                b',' => {}
                                _ => return Err("JSON array delimiter".into()),
                            }
                        }
                    }
                    Json::Array(a)
                }
                b'{' => {
                    self.pos += 1;
                    self.ws();
                    let mut o = BTreeMap::new();
                    if self.data.get(self.pos) == Some(&b'}') {
                        self.pos += 1;
                    } else {
                        loop {
                            self.ws();
                            let key = self.string()?;
                            self.ws();
                            if self.byte()? != b':' {
                                return Err("JSON object colon".into());
                            }
                            let val = self.value(depth + 1)?;
                            if o.insert(key, val).is_some() {
                                return Err("duplicate JSON object key".into());
                            }
                            self.ws();
                            match self.byte()? {
                                b'}' => break,
                                b',' => {}
                                _ => return Err("JSON object delimiter".into()),
                            }
                        }
                    }
                    Json::Object(o)
                }
                _ => return Err("unsupported JSON value (unsigned integers only)".into()),
            },
        )
    }
}
pub fn parse_json(bytes: &[u8]) -> Result<Json> {
    if bytes.len() > 1048576 {
        return Err("metadata exceeds 1 MiB".into());
    }
    let mut p = Parser {
        data: bytes,
        pos: 0,
        nodes: 0,
    };
    let result = p.value(0)?;
    p.ws();
    if p.pos != bytes.len() {
        return Err("trailing JSON bytes".into());
    }
    Ok(result)
}
pub fn parse_canonical(bytes: &[u8]) -> Result<Json> {
    let j = parse_json(bytes)?;
    if j.canonical() != bytes {
        return Err("noncanonical metadata JSON".into());
    }
    Ok(j)
}

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];
/// Metadata identity only. Instruction SHA256R/MSG must not call this helper.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = [
        0x6a09e667u32,
        0xbb67ae85,
        0x3c6ef372,
        0xa54ff53a,
        0x510e527f,
        0x9b05688c,
        0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let blocks = (data.len() + 9).div_ceil(64);
    for block in 0..blocks {
        let mut b = [0u8; 64];
        for (i, byte) in b.iter_mut().enumerate() {
            let offset = block * 64 + i;
            if offset < data.len() {
                *byte = data[offset];
            } else if offset == data.len() {
                *byte = 128;
            }
        }
        if block == blocks - 1 {
            b[56..].copy_from_slice(&bit_len.to_be_bytes());
        }
        let mut w = [0u32; 64];
        for (i, c) in b.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*c);
        }
        for i in 16..64 {
            let x = w[i - 15];
            let y = w[i - 2];
            w[i] = (x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3))
                .wrapping_add(w[i - 16])
                .wrapping_add(w[i - 7])
                .wrapping_add(y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10));
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut k] = h;
        for i in 0..64 {
            let t1 = k
                .wrapping_add(e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25))
                .wrapping_add((e & f) ^ (!e & g))
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let t2 = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22))
                .wrapping_add((a & b) ^ (a & c) ^ (b & c));
            k = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (n, v) in [a, b, c, d, e, f, g, k].into_iter().enumerate() {
            h[n] = h[n].wrapping_add(v);
        }
    }
    let mut out = [0; 32];
    for (n, v) in h.into_iter().enumerate() {
        out[n * 4..n * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}
pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    use std::fmt::Write;
    for b in bytes {
        write!(out, "{b:02x}").unwrap();
    }
    out
}
pub fn digest(s: &str) -> Result<[u8; 32]> {
    if s.len() != 64 {
        return Err("SHA-256 digest must have 64 lowercase hex digits".into());
    }
    let mut out = [0; 32];
    for (n, c) in s.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let mut v = 0;
        for b in c {
            v = (v << 4)
                | match b {
                    b'0'..=b'9' => b - b'0',
                    b'a'..=b'f' => b - b'a' + 10,
                    _ => return Err("noncanonical digest".into()),
                };
        }
        out[n] = v;
    }
    Ok(out)
}
