//! Deterministic local lesson mutation and consolidation of already supplied
//! data, under original Bot folder/lock and approval/model/scheduler authority.
//! Native returns an eligibility receipt only; original mode/permissions and
//! explicit approval decide whether standing promotion actually occurs.
use super::{key, none, D, O};
use pyo3::{
    prelude::*,
    types::{PyDict, PyList, PySet, PyString, PyTuple},
};
fn get<'p>(v: &O<'p>, k: &str) -> PyResult<O<'p>> {
    v.call_method1("get", (k,))
}
fn default<'p, T: IntoPyObject<'p>>(v: &O<'p>, k: &str, d: T) -> PyResult<O<'p>> {
    v.call_method1("get", (k, d))
}
fn truth(v: &O<'_>, k: &str) -> PyResult<bool> {
    get(v, k)?.is_truthy()
}
fn or_else<'p>(a: O<'p>, b: O<'p>) -> PyResult<O<'p>> {
    if a.is_truthy()? {
        Ok(a)
    } else {
        Ok(b)
    }
}
fn txt<'p>(p: Python<'p>, s: &str) -> PyResult<O<'p>> {
    Ok(s.into_pyobject(p)?.into_any())
}
fn refuted(v: &O<'_>) -> PyResult<bool> {
    Ok(v.eq("contradicted")? || v.eq("superseded")?)
}
fn strip<'p>(v: &O<'p>) -> PyResult<O<'p>> {
    v.call_method0("strip")
}
fn recur<'p>(codec: &O<'p>, v: &O<'p>, ts: &O<'p>) -> PyResult<O<'p>> {
    codec.getattr("recurrence_30d")?.call1((v, ts))
}
fn normalized<'p>(codec: &O<'p>, a: &O<'p>, b: &O<'p>) -> PyResult<bool> {
    let norm = codec.getattr("norm")?;
    Ok(norm
        .call1((default(a, "when", "")?,))?
        .eq(norm.call1((default(b, "when", "")?,))?)?
        && norm
            .call1((a.get_item("text")?,))?
            .eq(norm.call1((b.get_item("text")?,))?)?)
}
fn standing(lessons: &O<'_>) -> PyResult<usize> {
    let mut n = 0;
    for i in lessons.try_iter()? {
        if truth(&i?, "loaded")? {
            n += 1;
        }
    }
    Ok(n)
}
#[pyfunction]
pub(crate) fn experience_upsert_data<'p>(
    lessons: &O<'p>,
    params: &D<'p>,
    codec: &O<'p>,
) -> PyResult<Bound<'p, PyTuple>> {
    let p = lessons.py();
    let text = key(params, "text")?;
    let when = key(params, "when")?;
    let state = key(params, "state")?;
    let lesson_id = key(params, "lesson_id")?;
    let note = key(params, "note")?;
    let ts = key(params, "ts")?;
    let mut entry = None;
    if lesson_id.is_truthy()? {
        for item in lessons.try_iter()? {
            let item = item?;
            if item.get_item("id")?.eq(&lesson_id)? {
                entry = Some(item);
                break;
            }
        }
    }
    if entry
        .as_ref()
        .map(|v| v.is_truthy())
        .transpose()?
        .unwrap_or(false)
        == false
    {
        let norm = codec.getattr("norm")?;
        for item in lessons.try_iter()? {
            let item = item?;
            if norm
                .call1((item.get_item("text")?,))?
                .eq(norm.call1((&text,))?)?
                && norm
                    .call1((default(&item, "when", "")?,))?
                    .eq(norm.call1((&when,))?)?
            {
                entry = Some(item);
                break;
            }
        }
    }
    let date = codec.getattr("iso")?.call1((&ts,))?;
    let requested_run = key(params, "run_id")?;
    let run = if requested_run.is_truthy()? {
        requested_run
    } else {
        txt(
            p,
            &format!(
                "run-{}",
                p.import("builtins")?
                    .getattr("int")?
                    .call1((&ts,))?
                    .str()?
                    .extract::<String>()?
            ),
        )?
    };
    let occ = PyDict::new(p);
    occ.set_item("at", &ts)?;
    occ.set_item("date", &date)?;
    occ.set_item("taskId", key(params, "task_id")?)?;
    occ.set_item("runId", &run)?;
    let is_refuted = refuted(&state)?;
    let entry = if let Some(v) = entry {
        v.set_item("text", strip(&text)?)?;
        v.set_item("date", &date)?;
        v.set_item("when", or_else(strip(&when)?, default(&v, "when", "")?)?)?;
        if !state.eq("pending")? || get(&v, "state")?.eq("stale")? {
            v.set_item("state", &state)?;
        }
        if is_refuted {
            v.set_item("loaded", false)?;
        }
        v.set_item("note", or_else(strip(&note)?, default(&v, "note", "")?)?)?;
        if !is_refuted {
            v.call_method1("setdefault", ("occurrences", PyList::empty(p)))?
                .call_method1("append", (&occ,))?;
        }
        if run.is_truthy()? {
            let runs = v.call_method1("setdefault", ("runs", PyList::empty(p)))?;
            if !runs.contains(&run)? {
                runs.call_method1("append", (&run,))?;
            }
        }
        v
    } else {
        let re = p.import("re")?;
        let mut hi = 0i64.into_pyobject(p)?.into_any();
        for i in lessons.try_iter()? {
            let id = default(&i?, "id", "")?.str()?;
            let m = re.call_method1("match", (r"^L-(\d+)$", id))?;
            if m.is_truthy()? {
                let number = p
                    .import("builtins")?
                    .getattr("int")?
                    .call1((m.call_method1("group", (1,))?,))?;
                if number.gt(&hi)? {
                    hi = number;
                }
            }
        }
        let id = hi
            .call_method1("__add__", (1,))?
            .call_method1("__format__", ("03d",))?
            .extract::<String>()?;
        let v = PyDict::new(p);
        v.set_item("id", format!("L-{id}"))?;
        v.set_item("text", strip(&text)?)?;
        v.set_item("when", strip(&when)?)?;
        v.set_item("state", &state)?;
        v.set_item("note", strip(&note)?)?;
        v.set_item(
            "source",
            or_else(
                key(params, "source")?,
                txt(
                    p,
                    &format!("bot:{}", key(params, "bot_id")?.str()?.extract::<String>()?),
                )?,
            )?,
        )?;
        v.set_item("date", &date)?;
        let runs = PyList::empty(p);
        if run.is_truthy()? {
            runs.append(&run)?;
        }
        v.set_item("runs", runs)?;
        let occurrences = PyList::empty(p);
        if !is_refuted {
            occurrences.append(&occ)?;
        }
        v.set_item("occurrences", occurrences)?;
        v.set_item("loaded", false)?;
        lessons.call_method1("append", (&v,))?;
        v.into_any()
    };
    let supersedes = key(params, "supersedes_id")?;
    let id = entry.get_item("id")?;
    if supersedes.is_truthy()? {
        for v in lessons.try_iter()? {
            let v = v?;
            if v.get_item("id")?.eq(&supersedes)? && !v.get_item("id")?.eq(&id)? {
                v.set_item("state", "superseded")?;
                v.set_item("loaded", false)?;
                v.set_item(
                    "note",
                    format!("superseded by {}", id.str()?.extract::<String>()?),
                )?;
            }
        }
    }
    let count = standing(lessons)?;
    let r = recur(codec, &entry, &ts)?;
    let times = r.get_item(0)?.extract::<usize>()?;
    let tasks = r.get_item(1)?.extract::<usize>()?;
    let st = get(&entry, "state")?;
    let candidate = !truth(&entry, "loaded")?
        && !refuted(&st)?
        && !st.eq("stale")?
        && times
            >= codec
                .getattr("PROMOTE_MIN_OCCURRENCES")?
                .extract::<usize>()?
        && tasks >= codec.getattr("PROMOTE_MIN_TASKS")?.extract::<usize>()?
        && count < codec.getattr("STANDING_LIMIT")?.extract::<usize>()?;
    // No original policy or permission is granted by this receipt.
    PyTuple::new(
        p,
        [
            entry,
            times.into_pyobject(p)?.into_any(),
            tasks.into_pyobject(p)?.into_any(),
            count.into_pyobject(p)?.into_any(),
            candidate.into_pyobject(p)?.to_owned().into_any(),
        ],
    )
}
#[pyfunction]
pub(crate) fn experience_standing_apply<'p>(
    lessons: &O<'p>,
    lesson_id: &O<'p>,
    loaded: bool,
    restore: &O<'p>,
    limit: usize,
) -> PyResult<Bound<'p, PyTuple>> {
    let p = lessons.py();
    let mut target = None;
    let mut others = 0;
    for i in lessons.try_iter()? {
        let i = i?;
        if i.get_item("id")?.eq(lesson_id)? {
            if target.is_none() {
                target = Some(i);
            }
        } else if truth(&i, "loaded")? {
            others += 1;
        }
    }
    let Some(target) = target else {
        return PyTuple::new(
            p,
            [txt(p, "not_found")?, none(p), none(p), none(p), none(p)],
        );
    };
    if loaded && others >= limit {
        return PyTuple::new(p, [txt(p, "conflict")?, none(p), none(p), none(p), none(p)]);
    }
    let previous = truth(&target, "loaded")?;
    let previous_state = or_else(get(&target, "state")?, txt(p, "pending")?)?
        .str()?
        .into_any();
    target.set_item("loaded", loaded)?;
    if !restore.is_none() {
        target.set_item("state", restore)?;
    } else if loaded && get(&target, "state")?.eq("pending")? {
        target.set_item("state", "verified")?;
    }
    PyTuple::new(
        p,
        [
            none(p),
            target,
            standing(lessons)?.into_pyobject(p)?.into_any(),
            previous.into_pyobject(p)?.to_owned().into_any(),
            previous_state,
        ],
    )
}
fn merge<'p>(target: &O<'p>, source: &O<'p>) -> PyResult<()> {
    let p = target.py();
    let seen = PySet::empty(p)?;
    let occurrences = target.call_method1("setdefault", ("occurrences", PyList::empty(p)))?;
    let receipt =
        |o: &O<'p>| PyTuple::new(p, [get(o, "date")?, get(o, "taskId")?, get(o, "runId")?]);
    for o in occurrences.try_iter()? {
        seen.add(receipt(&o?)?)?;
    }
    for o in default(source, "occurrences", PyList::empty(p))?.try_iter()? {
        let o = o?;
        let key = receipt(&o)?;
        if !seen.contains(&key)? {
            occurrences.call_method1("append", (o.downcast::<PyDict>()?.copy()?,))?;
            seen.add(key)?;
        }
    }
    for run in default(source, "runs", PyList::empty(p))?.try_iter()? {
        let run = run?;
        let target_runs = target.call_method1("setdefault", ("runs", PyList::empty(p)))?;
        if !target_runs.contains(&run)? {
            target_runs.call_method1("append", (run,))?;
        }
    }
    target.set_item(
        "date",
        p.import("builtins")?
            .getattr("max")?
            .call1((default(target, "date", "")?, default(source, "date", "")?))?,
    )?;
    target.set_item(
        "loaded",
        truth(target, "loaded")? || truth(source, "loaded")?,
    )?;
    let st = get(source, "state")?;
    if refuted(&st)? {
        target.set_item("state", st)?;
        target.set_item("loaded", false)?;
        target.set_item(
            "note",
            or_else(get(source, "note")?, default(target, "note", "")?)?,
        )?;
    } else if st.eq("verified")? && get(target, "state")?.eq("pending")? {
        target.set_item("state", "verified")?;
    }
    Ok(())
}
#[pyfunction]
pub(crate) fn experience_apply_consolidation<'p>(
    lessons: &O<'p>,
    plan: &O<'p>,
    snap: &O<'p>,
    ts: &O<'p>,
    codec: &O<'p>,
) -> PyResult<Bound<'p, PyTuple>> {
    let p = lessons.py();
    let by_id = PyDict::new(p);
    let unchanged = PySet::empty(p)?;
    let dropped = PySet::empty(p)?;
    for i in lessons.try_iter()? {
        let i = i?;
        let id = i.get_item("id")?;
        by_id.set_item(&id, &i)?;
        if snap
            .call_method1("get", (&id,))?
            .eq(codec.getattr("lesson_signature")?.call1((&i,))?)?
        {
            unchanged.add(id)?;
        }
    }
    let mut merged = 0usize;
    if plan.is_instance_of::<PyDict>() {
        for m in or_else(get(plan, "merges")?, PyList::empty(p).into_any())?.try_iter()? {
            let m = m?;
            if !m.is_instance_of::<PyDict>() {
                continue;
            }
            let keep = get(&m, "keep")?;
            let drop = get(&m, "drop")?;
            if !keep.is_instance_of::<PyString>()
                || !by_id.contains(&keep)?
                || !unchanged.contains(&keep)?
                || dropped.contains(&keep)?
                || !drop.is_instance_of::<PyList>()
            {
                continue;
            }
            let mut did_any = false;
            for id in drop.try_iter()? {
                let id = id?;
                if id.is_instance_of::<PyString>()
                    && !id.eq(&keep)?
                    && unchanged.contains(&id)?
                    && !dropped.contains(&id)?
                {
                    merge(
                        &by_id.as_any().get_item(&keep)?,
                        &by_id.as_any().get_item(&id)?,
                    )?;
                    dropped.add(id)?;
                    merged += 1;
                    did_any = true;
                }
            }
            if did_any {
                let target = by_id.as_any().get_item(&keep)?;
                for field in ["text", "when"] {
                    let v = get(&m, field)?;
                    if v.is_instance_of::<PyString>() && strip(&v)?.is_truthy()? {
                        target.set_item(field, strip(&v)?)?;
                    }
                }
            }
        }
        for u in or_else(get(plan, "updates")?, PyList::empty(p).into_any())?.try_iter()? {
            let u = u?;
            if !u.is_instance_of::<PyDict>() {
                continue;
            }
            let id = get(&u, "id")?;
            if !id.is_instance_of::<PyString>()
                || !unchanged.contains(&id)?
                || dropped.contains(&id)?
            {
                continue;
            }
            let target = by_id.as_any().get_item(&id)?;
            let st = get(&u, "state")?;
            if st.is_instance_of::<PyString>() && codec.getattr("VALID_STATES")?.contains(&st)? {
                target.set_item("state", &st)?;
                if refuted(&st)? {
                    target.set_item("loaded", false)?;
                }
            }
            let note = get(&u, "note")?;
            if note.is_instance_of::<PyString>() && strip(&note)?.is_truthy()? {
                target.set_item("note", strip(&note)?)?;
            }
        }
        for id in or_else(get(plan, "demote")?, PyList::empty(p).into_any())?.try_iter()? {
            let id = id?;
            if id.is_instance_of::<PyString>()
                && unchanged.contains(&id)?
                && !dropped.contains(&id)?
            {
                by_id.as_any().get_item(id)?.set_item("loaded", false)?;
            }
        }
    }
    let dedup = PyList::empty(p);
    for i in lessons.try_iter()? {
        let i = i?;
        if dropped.contains(i.get_item("id")?)? {
            continue;
        }
        let mut found = None;
        for target in dedup.iter() {
            if normalized(codec, &target, &i)? {
                found = Some(target);
                break;
            }
        }
        if let Some(target) = found {
            merge(&target, &i)?;
            merged += 1;
        } else {
            dedup.append(i)?;
        }
    }
    let cutoff = codec.getattr("iso")?.call1((ts.call_method1(
        "__sub__",
        (codec.getattr("RECURRENCE_WINDOW_DAYS")?.extract::<i64>()? * 86400,),
    )?,))?;
    let mut stale = 0usize;
    let mut superseded = 0usize;
    for item in dedup.iter() {
        let st = get(&item, "state")?;
        if refuted(&st)? {
            item.set_item("loaded", false)?;
            superseded += 1;
        } else if !truth(&item, "loaded")?
            && recur(codec, &item, ts)?.get_item(0)?.eq(0)?
            && default(&item, "date", "")?.lt(&cutoff)?
            && !st.eq("stale")?
        {
            item.set_item("state", "stale")?;
            item.set_item(
                "note",
                or_else(get(&item, "note")?, txt(p, "not seen for 30 days")?)?,
            )?;
            stale += 1;
        }
    }
    let limit = codec.getattr("STANDING_LIMIT")?.extract::<usize>()?;
    let mut standings = Vec::<(O<'p>, Bound<'p, PyTuple>)>::new();
    for item in dedup.iter() {
        if truth(&item, "loaded")? {
            standings.push((
                item.clone(),
                PyTuple::new(p, [recur(codec, &item, ts)?, default(&item, "date", "")?])?,
            ));
        }
    }
    // Exact stable descending order with Python tuple comparison, no provider/model.
    if standings.len() > limit {
        for i in 1..standings.len() {
            let mut j = i;
            while j > 0 && standings[j].1.gt(&standings[j - 1].1)? {
                standings.swap(j, j - 1);
                j -= 1;
            }
        }
        let keep = PySet::empty(p)?;
        for (item, _) in standings.iter().take(limit) {
            keep.add(item.get_item("id")?)?;
        }
        for item in dedup.iter() {
            if truth(&item, "loaded")? && !keep.contains(item.get_item("id")?)? {
                item.set_item("loaded", false)?;
            }
        }
    }
    PyTuple::new(
        p,
        [
            dedup.into_any(),
            merged.into_pyobject(p)?.into_any(),
            stale.into_pyobject(p)?.into_any(),
            superseded.into_pyobject(p)?.into_any(),
        ],
    )
}
