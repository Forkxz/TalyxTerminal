//! Deterministic Agent routine metadata, observed reference receipts and local
//! compaction/memory card journal. Original validated source selection/schema,
//! scheduler/dispatch, safe-source predicate and all auth remain original.
use super::{decode, key, none, rows, sql, D, O};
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
fn txt<'p>(p: Python<'p>, s: &str) -> PyResult<O<'p>> {
    Ok(s.into_pyobject(p)?.into_any())
}
fn source_string(v: &O<'_>) -> PyResult<String> {
    v.str()?.extract()
}
#[pyfunction]
pub(crate) fn routine_event_fields<'p>(
    original: &O<'p>,
    source: &O<'p>,
    params: &O<'p>,
) -> PyResult<D<'p>> {
    let p = original.py();
    let changed = !get(original, "source")?.eq(source)? || !get(original, "params")?.eq(params)?;
    let rule = PyDict::new(p);
    rule.set_item("kind", "event")?;
    rule.set_item("source", source)?;
    rule.set_item("params", params)?;
    rule.set_item(
        "cursor",
        if changed {
            none(p)
        } else {
            get(original, "cursor")?
        },
    )?;
    let version = default(original, "subscriptionVersion", 0)?;
    rule.set_item(
        "subscriptionVersion",
        if changed {
            version.call_method1("__add__", (1,))?
        } else {
            version
        },
    )?;
    if !changed {
        for k in ["subscriptionError", "subscriptionErrorCode"] {
            let v = get(original, k)?;
            if v.is_truthy()? {
                rule.set_item(k, v)?;
            }
        }
    }
    Ok(rule)
}
#[pyfunction]
pub(crate) fn routine_resume_event<'p>(routine: &D<'p>) -> PyResult<D<'p>> {
    let out = routine.copy()?;
    for k in ["subscriptionError", "subscriptionErrorCode"] {
        if out.contains(k)? {
            out.del_item(k)?;
        }
    }
    out.set_item("cursor", out.py().None())?;
    out.set_item(
        "subscriptionVersion",
        default(routine.as_any(), "subscriptionVersion", 0)?.call_method1("__add__", (1,))?,
    )?;
    Ok(out)
}
fn valid_target(t: &O<'_>, nonempty: bool) -> PyResult<bool> {
    for k in ["module", "panelType", "objectId"] {
        let v = get(t, k)?;
        if !v.is_instance_of::<PyString>() || (nonempty && !v.is_truthy()?) {
            return Ok(false);
        }
    }
    Ok(true)
}
#[pyfunction]
pub(crate) fn reference_panel_targets<'p>(
    s: &O<'p>,
    conversation: &O<'p>,
) -> PyResult<Bound<'p, PyList>> {
    let p = s.py();
    let out = PyList::empty(p);
    for r in rows(s,"SELECT value FROM cards WHERE conversation=? AND json_extract(value,'$.type') IN ('summary','changes','task','result','answer')",(conversation,))?{
        let card=decode(r.get_item(0)?)?;let typ=key(&card,"type")?;
        let candidates=PyList::empty(p);
        if typ.eq("answer")?{
            let view=get(card.as_any(),"view")?;
            if view.is_instance_of::<PyDict>()&&get(card.as_any(),"role")?.eq("user")?{
                for v in default(&view,"openTargets",PyList::empty(p))?.try_iter()?{candidates.append(v?)?;}
            }
        }else if typ.eq("changes")?{
            for v in key(&card,"items")?.try_iter()?{candidates.append(get(&v?,"openTarget")?)?;}
        }else{candidates.append(get(card.as_any(),"openTarget")?)?;}
        for t in candidates.iter(){if t.is_instance_of::<PyDict>()&&valid_target(&t,true)?{
            let target=PyDict::new(p);for k in ["module","panelType","objectId"]{target.set_item(k,t.get_item(k)?)?;}
            let title=get(card.as_any(),"title")?;
            let title=if title.is_truthy()?{title}else{t.get_item("module")?.call_method0("capitalize")?};
            out.append(PyTuple::new(p,[target.into_any(),title])?)?;
        }}
    }
    Ok(out)
}
#[pyfunction]
pub(crate) fn reference_observed_panels<'p>(
    s: &O<'p>,
    conversation: &O<'p>,
    panel_url: &O<'p>,
) -> PyResult<D<'p>> {
    let p = s.py();
    let panels = PyDict::new(p);
    for pair in reference_panel_targets(s, conversation)?.iter() {
        let target = pair.get_item(0)?;
        let title = pair.get_item(1)?;
        panels.set_item(
            panel_url.call1((&target,))?,
            PyTuple::new(p, [txt(p, "object")?, target, title])?,
        )?;
    }
    for r in rows(s,"SELECT value FROM calls WHERE conversation=? AND json_extract(value,'$.state')='completed' AND (json_extract(value,'$.action') IN ('platform.panels.open','platform.panels.open_target') OR json_type(value,'$.result.openTarget')='object') ORDER BY rowid",(conversation,))?{
        let call=decode(r.get_item(0)?)?;let args=key(&call,"input")?;let result=key(&call,"result")?;let action=key(&call,"action")?;
        if action.eq("platform.panels.open")?{
            let typ=args.get_item("type")?;let parts=typ.call_method1("split",(".",1))?;
            // Original split requires both elements.
            if parts.len()?!=2 {return Err(pyo3::exceptions::PyValueError::new_err("invalid panel type"));}
            let module=parts.get_item(0)?;let panel=parts.get_item(1)?;
            let target=PyDict::new(p);target.set_item("type",typ)?;target.set_item("panelId",result.get_item("panelId")?)?;
            let entry=PyTuple::new(p,[txt(p,"panel")?,target.into_any(),module.call_method0("capitalize")?])?;
            panels.set_item(result.get_item("panelId")?,&entry)?;
            panels.set_item(format!("talyx://{}/{}",source_string(&module)?,source_string(&panel)?),entry)?;
        }else{
            let target=if action.eq("platform.panels.open_target")?{args}else{result.get_item("openTarget")?};
            if !valid_target(&target,false)?{continue;}
            let url=panel_url.call1((&target,))?;
            if !panels.contains(&url)?{
                let title=target.get_item("module")?.call_method0("capitalize")?;
                panels.set_item(&url,PyTuple::new(p,[txt(p,"object")?,target,title])?)?;
            }
            if action.eq("platform.panels.open_target")?{panels.set_item(result.get_item("panelId")?,panels.as_any().get_item(url)?)?;}
        }
    }
    Ok(panels)
}
#[pyfunction]
pub(crate) fn reference_read_sources<'p>(
    s: &O<'p>,
    conversation: &O<'p>,
    sources: &O<'p>,
) -> PyResult<Bound<'p, PySet>> {
    let p = s.py();
    let urls = PySet::empty(p)?;
    for item in sources.try_iter()? {
        urls.add(item?.get_item("url")?)?;
    }
    for r in rows(s,"SELECT value FROM calls WHERE conversation=? AND json_extract(value,'$.action')='agent.search_web' AND json_extract(value,'$.state')='completed'",(conversation,))?{
        let call=decode(r.get_item(0)?)?;let result=key(&call,"result")?;
        if get(&key(&call,"input")?,"mode")?.eq("page")?{
            if result.contains("url")?{urls.add(result.get_item("url")?)?;}
        }else{for item in result.get_item("sources")?.try_iter()?{urls.add(item?.get_item("url")?)?;}}
    }
    for r in rows(s,"SELECT value FROM cards WHERE conversation=? AND json_extract(value,'$.type')='answer' AND json_extract(value,'$.role')='assistant'",(conversation,))?{
        for item in key(&decode(r.get_item(0)?)?,"sources")?.try_iter()?{urls.add(item?.get_item("url")?)?;}
    }
    Ok(urls)
}
#[pyfunction]
pub(crate) fn reference_link<'p>(
    label: &O<'p>,
    href: &O<'p>,
    whole: &O<'p>,
    panels: &D<'p>,
    workspace: &O<'p>,
    read_sources: &O<'p>,
    safe_source: &O<'p>,
    uuid: &O<'p>,
) -> PyResult<Bound<'p, PyTuple>> {
    let p = href.py();
    let h = href.extract::<String>()?;
    let (kind, target, label) = if h.starts_with("http://") || h.starts_with("https://") {
        // Original safe-source gate still runs, no network or provenance bypass.
        if !read_sources.contains(href)?
            || !safe_source.call1((href,))?.is_truthy()?
            || label.len()? > 200
        {
            return PyTuple::new(p, [label.clone(), none(p)]);
        }
        let target = PyDict::new(p);
        target.set_item("url", href)?;
        (txt(p, "source")?, target.into_any(), label.clone())
    } else {
        let mut address = h.clone();
        if let Some(raw) = h.strip_prefix("talyx://") {
            let urllib = p.import("urllib.parse")?;
            let mut parts = Vec::new();
            let kw = PyDict::new(p);
            kw.set_item("safe", "")?;
            for part in raw.split('/') {
                let decoded = urllib.getattr("unquote")?.call1((part,))?;
                parts.push(
                    urllib
                        .getattr("quote")?
                        .call((decoded,), Some(&kw))?
                        .extract::<String>()?,
                );
            }
            address = format!("talyx://{}", parts.join("/"));
        }
        let Some(value) = panels.get_item(address)? else {
            return PyTuple::new(
                p,
                [
                    if label.is_truthy()? {
                        label.clone()
                    } else {
                        whole.clone()
                    },
                    none(p),
                ],
            );
        };
        let kind = value.get_item(0)?;
        let target = value.get_item(1)?;
        let title = value.get_item(2)?;
        let label = if !label.is_truthy()?
            || label.eq(href)?
            || label.eq(get(&target, "panelId")?)?
            || label.eq(get(&target, "objectId")?)?
        {
            title
        } else {
            label.clone()
        };
        (kind, target, label)
    };
    let id = uuid.call0()?.getattr("hex")?;
    let reference = PyDict::new(p);
    reference.set_item("id", &id)?;
    reference.set_item("kind", kind)?;
    reference.set_item("workspaceId", workspace)?;
    reference.set_item("target", target)?;
    reference.set_item("label", label)?;
    reference.set_item("href", href)?;
    PyTuple::new(
        p,
        [
            txt(p, &format!("[[ref:{}]]", id.extract::<String>()?))?,
            reference.into_any(),
        ],
    )
}
#[pyfunction]
pub(crate) fn references_store(s: &O<'_>, turn: &O<'_>, refs: &O<'_>) -> PyResult<()> {
    let p = s.py();
    let json = p.import("json")?;
    for r in refs.try_iter()? {
        let r = r?;
        sql(
            s,
            "INSERT INTO references_data VALUES (?,?,?,?)",
            (
                r.get_item("id")?,
                turn.get_item("conversationId")?,
                turn.get_item("id")?,
                json.call_method1("dumps", (&r,))?,
            ),
        )?;
    }
    Ok(())
}
#[pyfunction]
pub(crate) fn compact_queue(s: &O<'_>, turn: &O<'_>, message: &O<'_>) -> PyResult<()> {
    let text = message.get_item("text")?;
    if text.eq("/compact")?
        || text
            .call_method1("startswith", ("/compact ",))?
            .is_truthy()?
    {
        sql(
            s,
            "INSERT OR IGNORE INTO compaction_requests VALUES (?,?,0)",
            (message.get_item("messageId")?, turn.get_item("id")?),
        )?;
    }
    Ok(())
}
#[pyfunction]
pub(crate) fn compact_pending<'p>(s: &O<'p>, turn: &O<'p>) -> PyResult<Bound<'p, PyList>> {
    let out = PyList::empty(s.py());
    for r in rows(
        s,
        "SELECT message FROM compaction_requests WHERE turn_id=? AND consumed=0",
        (turn.get_item("id")?,),
    )? {
        out.append(r.get_item(0)?)?;
    }
    Ok(out)
}
#[pyfunction]
pub(crate) fn compact_consume(s: &O<'_>, messages: &O<'_>) -> PyResult<()> {
    for message in messages.try_iter()? {
        sql(
            s,
            "UPDATE compaction_requests SET consumed=1 WHERE message=?",
            (message?,),
        )?;
    }
    Ok(())
}
#[pyfunction]
pub(crate) fn compact_release(s: &O<'_>, conversation: &O<'_>) -> PyResult<()> {
    sql(s,"DELETE FROM compaction_requests WHERE turn_id IN (SELECT id FROM turns WHERE conversation=?)",(conversation,))?;
    Ok(())
}
#[pyfunction]
pub(crate) fn memory_card_receipt<'p>(
    card: &D<'p>,
    values: &O<'p>,
) -> PyResult<Bound<'p, PyTuple>> {
    let p = card.py();
    let expected = key(card, "memory")?.get_item("id")?;
    for v in values.try_iter()? {
        let v = v?;
        if v.get_item("id")?.eq(&expected)? {
            let updated = card.copy()?;
            updated.set_item("memory", &v)?;
            return PyTuple::new(p, [v, updated.into_any()]);
        }
    }
    Err(pyo3::exceptions::PyStopIteration::new_err(""))
}
