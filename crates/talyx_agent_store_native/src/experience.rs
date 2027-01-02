//! Local Bot experience data codec and summary/backup metadata only. Original
//! scope, lock, atomic file writes, promotion/approval, scheduler and provider
//! orchestration are unchanged. No filesystem or model/tool access.
use super::{key, none, D, O};
use pyo3::{
    prelude::*,
    types::{PyDict, PyInt, PyList, PyTuple},
};
use std::collections::HashSet;
fn get<'p>(v: &O<'p>, k: &str) -> PyResult<O<'p>> {
    v.call_method1("get", (k,))
}
fn getdefault<'p, T: IntoPyObject<'p>>(v: &O<'p>, k: &str, default: T) -> PyResult<O<'p>> {
    v.call_method1("get", (k, default))
}
fn strip(v: &O<'_>) -> PyResult<String> {
    v.call_method0("strip")?.extract()
}
fn truth(v: &O<'_>, k: &str) -> PyResult<bool> {
    get(v, k)?.is_truthy()
}
fn lines<'p>(text: &O<'p>) -> PyResult<Vec<O<'p>>> {
    text.call_method0("splitlines")?.extract()
}
fn string(v: &O<'_>) -> PyResult<String> {
    v.str()?.extract()
}
fn dict_copy<'p>(v: &O<'p>) -> PyResult<D<'p>> {
    v.downcast::<PyDict>()?.copy()
}
fn values<'p>(v: &O<'p>) -> PyResult<Vec<O<'p>>> {
    v.try_iter()?.collect()
}
fn empty_list(p: Python<'_>) -> Bound<'_, PyList> {
    PyList::empty(p)
}
fn to_string<'p>(p: Python<'p>, s: &str) -> PyResult<O<'p>> {
    Ok(s.into_pyobject(p)?.into_any())
}
fn cell(v: &O<'_>) -> PyResult<String> {
    let raw = if v.is_truthy()? {
        string(v)?
    } else {
        String::new()
    };
    strip(&to_string(
        v.py(),
        &raw.replace('|', "\\|").replace(['\r', '\n'], " "),
    )?)
}
fn today<'p>(codec: &O<'p>) -> PyResult<O<'p>> {
    codec
        .getattr("iso")?
        .call1((codec.getattr("time")?.call_method0("time")?,))
}
fn manual<'p>(
    p: Python<'p>,
    id: &O<'p>,
    text: &str,
    when: &str,
    state: &str,
    note: &str,
    date: &O<'p>,
    runs: &Bound<'p, PyList>,
    loaded: bool,
) -> PyResult<D<'p>> {
    let r = PyDict::new(p);
    r.set_item("id", id)?;
    r.set_item("text", text)?;
    r.set_item("when", when)?;
    r.set_item("state", state)?;
    r.set_item("note", note)?;
    r.set_item("source", "manual")?;
    r.set_item("date", date)?;
    r.set_item("runs", runs)?;
    r.set_item("occurrences", empty_list(p))?;
    r.set_item("loaded", loaded)?;
    Ok(r)
}
fn next_id(used: &mut HashSet<String>, next: &mut usize) -> String {
    loop {
        let id = format!("L-{:03}", *next);
        *next += 1;
        if used.insert(id.clone()) {
            return id;
        }
    }
}
#[pyfunction]
pub(crate) fn experience_parse<'p>(text: &O<'p>, codec: &O<'p>) -> PyResult<Bound<'p, PyList>> {
    let p = text.py();
    let result = empty_list(p);
    if strip(text)?.is_empty() {
        return Ok(result);
    }
    let m = codec
        .getattr("_LESSONS_META_RE")?
        .call_method1("search", (text,))?;
    if m.is_truthy()? {
        let parsed = p
            .import("json")?
            .call_method1("loads", (m.call_method1("group", (1,))?,));
        match parsed {
            Ok(v) => {
                if v.is_instance_of::<PyDict>() && get(&v, "lessons")?.is_instance_of::<PyList>() {
                    for i in values(&get(&v, "lessons")?)? {
                        if i.is_instance_of::<PyDict>() && truth(&i, "id")? {
                            result.append(dict_copy(&i)?)?;
                        }
                    }
                    return Ok(result);
                }
            }
            Err(e) => {
                if !e.is_instance_of::<pyo3::exceptions::PyValueError>(p) {
                    return Err(e);
                }
            }
        }
    }
    let mut in_loaded = false;
    let mut bullets = Vec::new();
    for raw in lines(text)? {
        let line = strip(&raw)?;
        if line.starts_with("## ") {
            in_loaded = line.starts_with("## Always loaded");
        } else if line.starts_with('|') && !line.starts_with("|---") && !line.starts_with("| ID ") {
            let cols = p
                .import("re")?
                .call_method1("split", (r"(?<!\\)\|", line.trim_matches('|')))?;
            let cols = values(&cols)?
                .iter()
                .map(|c| strip(c).map(|s| s.replace("\\|", "|")))
                .collect::<PyResult<Vec<_>>>()?;
            if cols.len() < 6 {
                continue;
            }
            let runs = empty_list(p);
            if cols.len() > 6 {
                for part in cols[6].split('·') {
                    let r = strip(&to_string(p, part)?)?;
                    if !r.is_empty() && r != "–" {
                        runs.append(r)?;
                    }
                }
            }
            let (st, note) = if let Some((state, note)) = cols[3].split_once('(') {
                let state = strip(&to_string(p, state)?)?;
                let note = strip(&to_string(p, note)?)?;
                let note = strip(&to_string(p, note.strip_suffix(')').unwrap_or(&note))?)?;
                (
                    if state.is_empty() {
                        "pending".into()
                    } else {
                        state
                    },
                    note,
                )
            } else {
                let state = strip(&to_string(p, &cols[3])?)?;
                (
                    if state.is_empty() {
                        "pending".into()
                    } else {
                        state
                    },
                    String::new(),
                )
            };
            let date = if cols[5].is_empty() {
                today(codec)?
            } else {
                to_string(p, &cols[5])?
            };
            result.append(manual(
                p,
                &to_string(p, &cols[0])?,
                &cols[1],
                &cols[2],
                &st,
                &note,
                &date,
                &runs,
                in_loaded,
            )?)?;
        } else {
            let m = codec
                .getattr("_BULLET_LESSON_RE")?
                .call_method1("match", (&line,))?;
            if m.is_truthy()? {
                let raw = strip(&m.call_method1("group", (1,))?)?;
                if raw.is_empty() {
                    continue;
                }
                let idmatch = codec
                    .getattr("_EXPLICIT_ID_RE")?
                    .call_method1("match", (&raw,))?;
                let (id, body) = if idmatch.is_truthy()? {
                    (
                        Some(idmatch.call_method1("group", (1,))?.extract::<String>()?),
                        strip(&idmatch.call_method1("group", (2,))?)?,
                    )
                } else {
                    (None, raw)
                };
                if !body.is_empty() {
                    bullets.push((id, body, in_loaded));
                }
            }
        }
    }
    let mut next = 1;
    if !result.is_empty() {
        let mut used = HashSet::new();
        for i in result.iter() {
            let id = i.get_item("id")?.extract::<String>()?;
            if !id.is_empty() {
                used.insert(id);
            }
        }
        for i in result.iter() {
            if !i.get_item("id")?.is_truthy()? {
                i.set_item("id", next_id(&mut used, &mut next))?;
            }
        }
        return Ok(result);
    }
    let mut used = bullets
        .iter()
        .filter_map(|(id, _, _)| id.clone())
        .collect::<HashSet<_>>();
    let date = today(codec)?;
    for (id, body, loaded) in bullets {
        let id = id.unwrap_or_else(|| next_id(&mut used, &mut next));
        result.append(manual(
            p,
            &to_string(p, &id)?,
            &body,
            "",
            if loaded { "verified" } else { "pending" },
            "",
            &date,
            &empty_list(p),
            loaded,
        )?)?;
    }
    Ok(result)
}
#[pyfunction]
pub(crate) fn experience_merge_metadata<'p>(
    lessons: &O<'p>,
    metadata: &O<'p>,
) -> PyResult<Bound<'p, PyList>> {
    let p = lessons.py();
    let by_id = PyDict::new(p);
    if metadata.is_instance_of::<PyList>() {
        for m in values(metadata)? {
            if m.is_instance_of::<PyDict>() && truth(&m, "id")? {
                by_id.set_item(m.get_item("id")?, m.clone())?;
            }
        }
    }
    let out = empty_list(p);
    for row in values(lessons)? {
        let item = dict_copy(&row)?;
        if let Some(prior) = by_id.get_item(key(&item, "id")?)? {
            if prior.is_truthy()? {
                let occ = get(&prior, "occurrences")?;
                if occ.is_instance_of::<PyList>() {
                    let items = empty_list(p);
                    for o in values(&occ)? {
                        if o.is_instance_of::<PyDict>() {
                            items.append(dict_copy(&o)?)?;
                        }
                    }
                    item.set_item("occurrences", items)?;
                }
                let source = get(&prior, "source")?;
                if source.is_truthy()? {
                    item.set_item("source", source)?;
                }
            }
        }
        out.append(item)?;
    }
    Ok(out)
}
fn render_row(i: &O<'_>, codec: &O<'_>, ts: &O<'_>) -> PyResult<String> {
    let p = i.py();
    // Keep the original recurrence estimator, independent from auto-promotion
    // and user approval rules. Native owns display ordering and rendering.
    let v = codec.getattr("recurrence_30d")?.call1((i, ts))?;
    let times = v.get_item(0)?.extract::<usize>()?;
    let tasks = v.get_item(1)?.extract::<usize>()?;
    let rec = if times > 0 {
        format!("{times} times · {tasks} tasks")
    } else {
        "–".into()
    };
    let state = string(&getdefault(i, "state", "pending")?)?;
    let note = strip(&getdefault(i, "note", "")?)?;
    let state = if note.is_empty() {
        state
    } else {
        format!("{state} ({note})")
    };
    let runs = values(&getdefault(i, "runs", empty_list(p))?)?;
    let run = to_string(p, " · ")?.call_method1(
        "join",
        (PyList::new(
            p,
            runs.iter().skip(runs.len().saturating_sub(6)),
        )?,),
    )?;
    let run = if run.is_truthy()? {
        run
    } else {
        to_string(p, "–")?
    };
    Ok(format!(
        "| {} | {} | {} | {} | {} | {} | {} |",
        cell(&i.get_item("id")?)?,
        cell(&i.get_item("text")?)?,
        cell(&getdefault(i, "when", "")?)?,
        cell(&to_string(p, &state)?)?,
        cell(&to_string(p, &rec)?)?,
        cell(&getdefault(i, "date", "")?)?,
        cell(&run)?
    ))
}
#[pyfunction]
pub(crate) fn experience_render<'p>(
    lessons: &O<'p>,
    ts: &O<'p>,
    codec: &O<'p>,
) -> PyResult<String> {
    let p = lessons.py();
    let vals = values(lessons)?;
    let ids = p.import("builtins")?.getattr("set")?.call0()?;
    let max = codec.getattr("STANDING_LIMIT")?.extract::<usize>()?;
    let mut loaded = Vec::new();
    for v in &vals {
        if truth(v, "loaded")? && loaded.len() < max {
            ids.call_method1("add", (v.get_item("id")?,))?;
            loaded.push(v);
        }
    }
    let head = codec.getattr("_TABLE_HEAD")?.extract::<String>()?;
    let mut parts = vec![
        format!("## Always loaded ({} / {})", loaded.len(), max),
        String::new(),
        head.clone(),
    ];
    for v in loaded {
        parts.push(render_row(v, codec, ts)?);
    }
    parts.extend([String::new(), "## The rest".into(), String::new(), head]);
    for v in &vals {
        if !ids
            .call_method1("__contains__", (v.get_item("id")?,))?
            .is_truthy()?
        {
            parts.push(render_row(v, codec, ts)?);
        }
    }
    parts.push(String::new());
    Ok(parts.join("\n"))
}
#[pyfunction]
pub(crate) fn experience_ledger_count(text: &O<'_>) -> PyResult<usize> {
    let mut n = 0;
    for line in lines(text)? {
        if line.extract::<String>()?.starts_with("### ") {
            n += 1;
        }
    }
    Ok(n)
}
#[pyfunction]
pub(crate) fn experience_summary_cache<'p>(
    sig: &D<'p>,
    lessons: &O<'p>,
    ledger: &O<'p>,
    backups: &O<'p>,
    limit: usize,
) -> PyResult<D<'p>> {
    let result = sig.copy()?;
    let count = lessons.len()?;
    let mut standing = 0;
    for i in values(lessons)? {
        if truth(&i, "loaded")? {
            standing += 1;
        }
    }
    result.set_item("lessonsCount", count)?;
    result.set_item("standingCount", standing.min(limit))?;
    result.set_item("ledgerCount", ledger)?;
    result.set_item("backupsCount", backups)?;
    Ok(result)
}
#[pyfunction]
pub(crate) fn experience_cached_summary<'p>(sig: &D<'p>, state: &D<'p>) -> PyResult<O<'p>> {
    let p = sig.py();
    let cached = get(state.as_any(), "summaryCache")?;
    let fields = [
        "lessonsCount",
        "standingCount",
        "ledgerCount",
        "backupsCount",
    ];
    let mut valid = cached.is_instance_of::<PyDict>();
    if valid {
        for k in ["lessonsStat", "ledgerStat", "backupsMtimeNs"] {
            valid &= get(&cached, k)?.eq(key(sig, k)?)?;
        }
        for k in fields {
            valid &= get(&cached, k)?.is_instance_of::<PyInt>();
        }
    }
    let absent = key(sig, "lessonsStat")?.is_none()
        && key(sig, "ledgerStat")?.is_none()
        && key(sig, "backupsMtimeNs")?.is_none();
    if !valid && !absent {
        return Ok(none(p));
    }
    let result = PyDict::new(p);
    for k in fields {
        if valid {
            result.set_item(k, get(&cached, k)?)?;
        } else {
            result.set_item(k, 0)?;
        }
    }
    result.set_item(
        "lastConsolidatedAt",
        get(state.as_any(), "lastConsolidatedAt")?,
    )?;
    Ok(result.into_any())
}
#[pyfunction]
pub(crate) fn experience_backup_order<'p>(entries: &O<'p>) -> PyResult<Bound<'p, PyList>> {
    // The original store enumerates only authorized local backup entries.
    // Python tuple comparison preserves original ordering/error semantics.
    let p = entries.py();
    let out = empty_list(p);
    for entry in values(entries)? {
        let k = PyTuple::new(p, [entry.get_item(0)?, entry.get_item(1)?])?;
        let mut index = out.len();
        for (i, existing) in out.iter().enumerate() {
            let other = PyTuple::new(p, [existing.get_item(0)?, existing.get_item(1)?])?;
            if k.gt(other)? {
                index = i;
                break;
            }
        }
        out.insert(index, entry)?;
    }
    Ok(out)
}
