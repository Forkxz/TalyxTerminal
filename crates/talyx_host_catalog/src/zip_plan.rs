//! Pure ZIP central-directory lexical and inventory safety planner.
//! Never opens an archive, accesses paths, extracts data, or writes files.
use super::Result;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

const MAX_FILES: usize = 50_000;
const MAX_MEMBER_BYTES: usize = 1_048_576;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CaseFacts {
    // Python supplies exact Unicode-version/context-sensitive transforms,
    // only for non-ASCII names; these facts are scoped to this exact rel.
    relative: String,
    lower: String,
    upper_stems: Vec<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Member {
    member: String,
    case: Option<CaseFacts>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Entry {
    member: String,
    case: Option<CaseFacts>,
    external_attr: Value,
    file_size: Value,
    directory: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Archive {
    count: usize,
    max_files: usize,
    entries: Vec<Entry>,
}

struct Relative {
    path: String,
    lower: String,
}
fn reserved(stem: &str) -> bool {
    matches!(stem, "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

fn lexical(member: &str, case: Option<&CaseFacts>) -> Result<Relative> {
    if member.len() > MAX_MEMBER_BYTES {
        return Err("unsupported");
    }
    let normalized = member.replace('\\', "/");
    let raw = normalized.as_bytes();
    if normalized.is_empty()
        || normalized.starts_with('/')
        || (raw.len() >= 2 && raw[0].is_ascii_alphabetic() && raw[1] == b':')
    {
        return Err("outside");
    }
    if normalized.contains('\0') || normalized.contains(':') {
        return Err("invalid-name");
    }
    let parts: Vec<&str> = normalized.split('/').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Err("empty-path");
    }
    let path = parts.join("/");
    // ASCII needs no host transform. Non-ASCII uses exact current Python
    // lower/upper primitive supplied by trusted Host, not possibly different
    // Unicode table versions or casefold instead of original lower().
    let facts = if member.is_ascii() {
        if case.is_some() {
            return Err("unsupported");
        }
        None
    } else {
        let facts = case.ok_or("unsupported")?;
        if facts.relative != path
            || facts.upper_stems.len() != parts.len()
            || facts.lower.len() > MAX_MEMBER_BYTES * 4
        {
            return Err("unsupported");
        }
        Some(facts)
    };
    for (i, part) in parts.iter().enumerate() {
        if matches!(*part, "." | "..") {
            return Err("outside");
        }
        if part.ends_with([' ', '.']) {
            return Err("invalid-name");
        }
        let stem = part
            .split_once('.')
            .map_or(*part, |(stem, _)| stem)
            .trim_end_matches([' ', '.']);
        if stem.is_ascii() {
            let upper = stem.to_ascii_uppercase();
            if let Some(facts) = facts {
                if facts.upper_stems[i] != upper {
                    return Err("unsupported");
                }
            }
            if reserved(&upper) {
                return Err("reserved");
            }
        } else {
            let upper = &facts.ok_or("unsupported")?.upper_stems[i];
            if upper.len() > MAX_MEMBER_BYTES * 4 {
                return Err("unsupported");
            }
            if reserved(upper) {
                return Err("reserved");
            }
        }
    }
    let lower = match facts {
        Some(f) => f.lower.clone(),
        None => path.to_ascii_lowercase(),
    };
    Ok(Relative { path, lower })
}

pub(crate) fn member(input: Member) -> Value {
    match lexical(&input.member, input.case.as_ref()) {
        Ok(rel) => json!({"kind":"ok","relative":rel.path}),
        Err(kind) => json!({"kind":kind}),
    }
}

fn declared_size(entry: &Entry) -> Result<u128> {
    if entry.directory {
        return Ok(0);
    }
    if let Some(n) = entry.file_size.as_u64() {
        return Ok(u128::from(n));
    }
    if entry.file_size.as_i64().is_some_and(|n| n < 0) {
        return Ok(0);
    }
    Err("Unsupported ZIP entry size")
}

pub(crate) fn scan(input: Archive) -> Result<Value> {
    if input.count > input.max_files {
        // Host omits entries above the configured count limit.
        return Ok(json!({"kind":"too-many"}));
    }
    if input.count != input.entries.len() || input.count > MAX_FILES {
        return Err("ZIP inventory bound or count mismatch");
    }
    let mut seen = HashMap::<String, String>::new();
    let mut plans = Vec::with_capacity(input.count);
    let mut included = Vec::new();
    for (index, entry) in input.entries.iter().enumerate() {
        // Preserve symlink-before-empty-skip and lexical-before-collision.
        let attr = match entry.external_attr.as_u64() {
            Some(n) if n <= u64::from(u32::MAX) => n,
            _ => {
                plans.push(json!({"index":index,"kind":"unsupported"}));
                return Ok(json!({"kind":"scan","plans":plans,"declaredTotal":null}));
            }
        };
        if ((attr >> 16) & 0o170000) == 0o120000 {
            plans.push(json!({"index":index,"kind":"symlink"}));
            return Ok(json!({"kind":"scan","plans":plans,"declaredTotal":null}));
        }
        if entry
            .member
            .replace('\\', "/")
            .trim_end_matches('/')
            .is_empty()
        {
            plans.push(json!({"index":index,"kind":"skip"}));
            continue;
        }
        let rel = match lexical(&entry.member, entry.case.as_ref()) {
            Ok(rel) => rel,
            Err(kind) => {
                plans.push(json!({"index":index,"kind":kind}));
                return Ok(json!({"kind":"scan","plans":plans,"declaredTotal":null}));
            }
        };
        if let Some(previous) = seen.get(&rel.lower) {
            let kind = if *previous == rel.path {
                "duplicate"
            } else {
                "case-collision"
            };
            // Python MUST physically resolve this path before collision
            // rejection, as in the original interleaved scan.
            plans.push(json!({"index":index,"kind":kind,"relative":rel.path}));
            return Ok(json!({"kind":"scan","plans":plans,"declaredTotal":null}));
        }
        seen.insert(rel.lower, rel.path.clone());
        plans.push(json!({"index":index,"kind":"ok","relative":rel.path}));
        included.push(index);
    }
    // Size facts only after the complete lexical inventory succeeds.
    // Actual Python file/stream limits stay authoritative later.
    let mut total = 0u128;
    for index in included {
        match declared_size(&input.entries[index])
            .and_then(|n| total.checked_add(n).ok_or("ZIP declared total bound"))
        {
            Ok(n) => total = n,
            Err(_) => return Ok(json!({"kind":"scan","plans":plans,"declaredTotal":null})),
        }
    }
    Ok(json!({"kind":"scan","plans":plans,"declaredTotal":total}))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn member_value(s: &str) -> Value {
        member(Member {
            member: s.into(),
            case: None,
        })
    }
    fn entry(s: &str, attr: u64, size: Value, dir: bool) -> Entry {
        Entry {
            member: s.into(),
            case: None,
            external_attr: json!(attr),
            file_size: size,
            directory: dir,
        }
    }
    #[test]
    fn lexical_exact_error_order() {
        for (s, reason) in [
            ("", "outside"),
            ("/root", "outside"),
            ("C:\\x:other", "outside"),
            ("foo:bar", "invalid-name"),
            ("foo\0x", "invalid-name"),
            ("x/../z", "outside"),
            ("foo./z", "invalid-name"),
            ("dir/CoN.txt", "reserved"),
            ("dir/COM9 .x", "reserved"),
            ("AUX/../base", "reserved"),
        ] {
            assert_eq!(member_value(s), json!({"kind":reason}), "{s:?}");
        }
        assert_eq!(
            member_value("a\\b//c/"),
            json!({"kind":"ok","relative":"a/b/c"})
        );
        assert_eq!(
            member_value("COM0.txt"),
            json!({"kind":"ok","relative":"COM0.txt"})
        );
    }
    #[test]
    fn ordered_prefix_symlink_collision_and_count() {
        let symlink = 0o120777u64 << 16;
        assert_eq!(
            scan(Archive {
                count: 2,
                max_files: 1,
                entries: vec![]
            })
            .unwrap(),
            json!({"kind":"too-many"})
        );
        let plans = scan(Archive {
            count: 3,
            max_files: 3,
            entries: vec![
                entry("/", 0, json!(10), false),
                entry("a\\b", 0, json!(1), false),
                entry("a/b", 0, json!(2), false),
            ],
        })
        .unwrap();
        assert_eq!(
            plans,
            json!({"kind":"scan","plans":[{"index":0,"kind":"skip"},
            {"index":1,"kind":"ok","relative":"a/b"},{"index":2,"kind":"duplicate","relative":"a/b"}],"declaredTotal":null})
        );
        let plan = scan(Archive {
            count: 2,
            max_files: 2,
            entries: vec![
                entry("/", symlink, json!(0), true),
                entry("C:/x", 0, json!(0), false),
            ],
        })
        .unwrap();
        assert_eq!(
            plan,
            json!({"kind":"scan","plans":[{"index":0,"kind":"symlink"}],"declaredTotal":null})
        );
    }
    #[test]
    fn exact_host_unicode_fold_and_wide_declared_total() {
        // Python lower() equates Kelvin K and ASCII K, unlike ASCII-only
        // or arbitrary casefold. Rust consumes exact scope-bound facts.
        let unicode = Entry {
            member: "K".into(),
            case: Some(CaseFacts {
                relative: "K".into(),
                lower: "k".into(),
                upper_stems: vec!["K".into()],
            }),
            external_attr: json!(0),
            file_size: json!(0),
            directory: false,
        };
        let plan = scan(Archive {
            count: 2,
            max_files: 2,
            entries: vec![entry("K", 0, json!(0), false), unicode],
        })
        .unwrap();
        assert_eq!(
            plan["plans"][1],
            json!({"index":1,"kind":"case-collision","relative":"K"})
        );
        assert_eq!(member_value("中文"), json!({"kind":"unsupported"}));
        let plan = scan(Archive {
            count: 4,
            max_files: 4,
            entries: vec![
                entry("a", 0, json!(u64::MAX), false),
                entry("b", 0, json!(u64::MAX), false),
                entry("c", 0, json!(-8), false),
                entry("d/", 0, json!(999), true),
            ],
        })
        .unwrap();
        assert_eq!(
            plan["declaredTotal"].to_string(),
            (u128::from(u64::MAX) * 2).to_string()
        );
    }
}
