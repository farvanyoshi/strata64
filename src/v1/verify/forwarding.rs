//! Ordered byte provenance, not a numerical execution engine.
use super::{domain::WordRange, model::*};
use std::collections::BTreeMap;
pub(super) fn load(
    fs: &[Footprint],
    bank: &BankFacts,
    words: Option<&BTreeMap<u64, u64>>,
) -> Value {
    let mut value = Value::unknown();
    let mut number = 0u64;
    let mut known = fs.len() == 1 && fs[0].bytes <= 8;
    for f in fs {
        if let Some(address) = f.starts.singleton() {
            for byte in 0..f.bytes {
                let Some(address) = address.checked_add(byte) else {
                    known = false;
                    continue;
                };
                let mut chosen = None;
                let mut uncertain = false;
                let point = Footprint {
                    space: f.space,
                    starts: WordRange::constant(address),
                    bytes: 1,
                    write: false,
                    affine: None,
                };
                for (store, data) in bank
                    .resources
                    .stores
                    .iter()
                    .zip(&bank.resources.store_values)
                    .rev()
                {
                    if store.disjoint(&point) {
                        continue;
                    }
                    value.dependencies.extend(&data.dependencies);
                    if let Some(start) = store.starts.singleton() {
                        chosen = data
                            .range
                            .singleton()
                            .map(|n| ((n >> ((address - start) * 8)) & 255) as u8);
                        if chosen.is_none() {
                            uncertain = true;
                        }
                        break;
                    }
                    uncertain = true;
                }
                if chosen.is_none() && !uncertain {
                    chosen = words
                        .and_then(|w| w.get(&(address & !7)))
                        .map(|n| ((n >> ((address & 7) * 8)) & 255) as u8);
                }
                if let Some(n) = chosen.filter(|_| !uncertain) {
                    if byte < 8 {
                        number |= (n as u64) << (byte * 8);
                    }
                } else {
                    known = false;
                }
            }
        } else {
            known = false;
            for (store, data) in bank
                .resources
                .stores
                .iter()
                .zip(&bank.resources.store_values)
            {
                if !store.disjoint(f) {
                    value.dependencies.extend(&data.dependencies);
                }
            }
        }
    }
    if known {
        value.range = WordRange::constant(number);
    }
    value
}
