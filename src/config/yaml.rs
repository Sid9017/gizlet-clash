//! Decode one document. Charge aliases as they expand, before copying the strings or
//! building the collections. serde_yaml's jump counter alone does not bound their size.
use crate::{Error, Result};
use serde::de::{DeserializeSeed, Deserializer, Error as _, MapAccess, SeqAccess, Visitor};
use serde_yaml::{Mapping, Value};
use std::fmt;

pub(super) const MAX_INPUT: usize = 8 * 1024 * 1024;

pub(super) fn parse(raw: &[u8]) -> Result<Mapping> {
    if raw.len() > MAX_INPUT {
        return Err(Error::TooLarge);
    }
    let text = std::str::from_utf8(raw).map_err(|_| Error::Invalid)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.trim().is_empty() || text.contains('\0') {
        return Err(Error::Invalid);
    }
    // The loader buffers YAML events before calling the visitor. Bound very dense
    // flow collections / block lists as well as the size of the expanded tree.
    if text
        .as_bytes()
        .windows(2)
        .filter(|pair| {
            matches!(pair[0], b'[' | b'{' | b',' | b'\n' | b'\r')
                || (matches!(pair[0], b'-' | b'?' | b':') && pair[1] == b' ')
        })
        .nth(1024 * 1024)
        .is_some()
    {
        return Err(Error::TooLarge);
    }
    let seed = Node {
        budget: &mut Budget {
            nodes: 300_000,
            bytes: (raw.len() * 32 + 65_536).min(2 * MAX_INPUT),
        },
        depth: 0,
    };
    match seed.deserialize(serde_yaml::Deserializer::from_str(text)) {
        Ok(Value::Mapping(root)) => Ok(root),
        _ => Err(Error::Invalid),
    }
}

struct Budget {
    nodes: usize,
    bytes: usize,
}

struct Node<'a> {
    budget: &'a mut Budget,
    depth: u8,
}

impl Node<'_> {
    fn child(&mut self) -> Node<'_> {
        Node {
            budget: self.budget,
            depth: self.depth + 1,
        }
    }
}

impl<'de> DeserializeSeed<'de> for Node<'_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> std::result::Result<Value, D::Error> {
        if self.depth > 40 || self.budget.nodes == 0 {
            return Err(D::Error::custom("YAML expansion limit"));
        }
        self.budget.nodes -= 1;
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Node<'_> {
    type Value = Value;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("plain YAML")
    }

    fn visit_unit<E>(self) -> std::result::Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E>(self, value: bool) -> std::result::Result<Value, E> {
        Ok(value.into())
    }

    fn visit_i64<E>(self, value: i64) -> std::result::Result<Value, E> {
        Ok(value.into())
    }

    fn visit_u64<E>(self, value: u64) -> std::result::Result<Value, E> {
        Ok(value.into())
    }

    fn visit_f64<E: serde::de::Error>(self, value: f64) -> std::result::Result<Value, E> {
        if !value.is_finite() {
            return Err(E::custom("invalid number"));
        }
        Ok(value.into())
    }

    fn visit_str<E: serde::de::Error>(self, value: &str) -> std::result::Result<Value, E> {
        if value.len() > self.budget.bytes || value.contains('\0') {
            return Err(E::custom("invalid scalar"));
        }
        self.budget.bytes -= value.len();
        Ok(value.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(mut self, mut seq: A) -> std::result::Result<Value, A::Error> {
        let mut values = vec![];
        while let Some(value) = seq.next_element_seed(self.child())? {
            values.push(value);
        }
        Ok(Value::Sequence(values))
    }

    fn visit_map<A: MapAccess<'de>>(mut self, mut map: A) -> std::result::Result<Value, A::Error> {
        let mut values = Mapping::new();
        while let Some(key) = map.next_key_seed(self.child())? {
            if !key.is_string() || values.contains_key(&key) {
                return Err(A::Error::custom("invalid or duplicate key"));
            }
            values.insert(key, map.next_value_seed(self.child())?);
        }
        // Resolve merges bottom up. Explicit entries win, then earlier maps win.
        // No nested `<<` may survive into the copy parsed by a different YAML library.
        if let Some(merge) = values.shift_remove("<<") {
            let sources = match merge {
                Value::Sequence(items) => items,
                item => vec![item],
            };
            for source in sources {
                let Value::Mapping(entries) = source else {
                    return Err(A::Error::custom("invalid merge"));
                };
                for (key, value) in entries {
                    values.entry(key).or_insert(value);
                }
            }
        }
        Ok(Value::Mapping(values))
    }
}
