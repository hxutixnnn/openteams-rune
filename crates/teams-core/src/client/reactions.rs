#[allow(unused_imports)]
use super::*;

pub(super) fn parse_reactions(props: &Value) -> Vec<Reaction> {
    if let Some(list) = props.get("reactions").and_then(|v| v.as_array()) {
        let mut out: Vec<Reaction> = Vec::new();
        for item in list {
            let key = s(item, "key").or_else(|| s(item, "type")).or_else(|| item.as_str().map(str::to_string));
            let Some(key) = key.filter(|k| !k.is_empty() && k != "acks") else {
                continue;
            };
            let count = item.get("count").and_then(|n| n.as_u64()).map(|n| n as u32).unwrap_or(1);
            if let Some(r) = out.iter_mut().find(|r| r.key == key) {
                r.count += count;
            } else {
                out.push(Reaction { key, count });
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    let Some(emotions) = props.get("emotions") else {
        return Vec::new();
    };
    let mut out: Vec<Reaction> = Vec::new();
    let mut add = |key: String| {
        if key == "acks" { return; }
        if let Some(r) = out.iter_mut().find(|r| r.key == key) {
            r.count += 1;
        } else {
            out.push(Reaction { key, count: 1 });
        }
    };
    match emotions {
        Value::Array(items) => {
            for item in items {
                if let Some(k) = item.as_str() {
                    add(k.to_string());
                } else if let Some(k) = s(item, "key") {
                    add(k);
                }
            }
        }
        Value::Object(map) => {
            for k in map.keys() {
                add(k.clone());
            }
        }
        _ => {}
    }
    out
}
