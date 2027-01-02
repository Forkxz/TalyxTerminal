//! Private attachment row/receipt state. Original authenticated conversation,
//! path/name/MIME/UTF-8/base64 guards and actual disk operations remain owner.
//! No filesystem operations or new scope/capability.
use super::{decode, encode, err, key, one, rows, sql, D, O};
use pyo3::prelude::*;
fn row<'p>(s: &O<'p>, cid: &O<'p>, id: &O<'p>, message: &str) -> PyResult<D<'p>> {
    let r = one(
        s,
        "SELECT conversation,value FROM attachments WHERE id=?",
        (id,),
    )?;
    if r.is_none() || !r.get_item("conversation")?.eq(cid)? {
        return Err(err(s.py(), "target_gone", message));
    }
    decode(r.get_item("value")?)
}
#[pyfunction]
pub(crate) fn attachment_read<'p>(s: &O<'p>, cid: &O<'p>, id: &O<'p>) -> PyResult<D<'p>> {
    let v = row(
        s,
        cid,
        id,
        "This attachment is unavailable in the conversation",
    )?;
    if !key(&v, "state")?.eq("complete")? {
        return Err(err(
            s.py(),
            "conflict",
            "This attachment upload is not complete",
        ));
    }
    Ok(v)
}
#[pyfunction]
pub(crate) fn attachment_upload_read<'p>(s: &O<'p>, cid: &O<'p>, id: &O<'p>) -> PyResult<D<'p>> {
    row(s, cid, id, "This attachment upload is unavailable")
}
#[pyfunction]
pub(crate) fn attachment_write(
    s: &O<'_>,
    cid: &O<'_>,
    id: &O<'_>,
    v: &D<'_>,
    replace: bool,
) -> PyResult<()> {
    // Original caller has already performed authorized disk write/touch.
    let q = if replace {
        "INSERT OR REPLACE INTO attachments VALUES (?,?,?)"
    } else {
        "INSERT INTO attachments VALUES (?,?,?)"
    };
    sql(s, q, (id, cid, encode(v)?))?;
    Ok(())
}
#[pyfunction]
pub(crate) fn attachment_chunk_prepare<'p>(
    s: &O<'p>,
    cid: &O<'p>,
    id: &O<'p>,
    offset: &O<'p>,
) -> PyResult<D<'p>> {
    let v = attachment_upload_read(s, cid, id)?;
    if !key(&v, "state")?.eq("uploading")? || !key(&v, "received")?.eq(offset)? {
        return Err(err(
            s.py(),
            "conflict",
            "The attachment upload offset changed",
        ));
    }
    Ok(v)
}
#[pyfunction]
pub(crate) fn attachment_chunk_validate<'p>(
    v: &D<'p>,
    offset: &O<'p>,
    size: usize,
) -> PyResult<()> {
    if size > 256 * 1024
        || offset
            .call_method1("__add__", (size,))?
            .gt(key(v, "size")?)?
    {
        return Err(err(
            v.py(),
            "invalid_input",
            "Upload at most 256 KiB per chunk within the declared file size",
        ));
    }
    Ok(())
}
#[pyfunction]
pub(crate) fn attachment_chunk_commit<'p>(
    s: &O<'p>,
    id: &O<'p>,
    v: &D<'p>,
    size: usize,
) -> PyResult<()> {
    v.set_item(
        "received",
        key(v, "received")?.call_method1("__add__", (size,))?,
    )?;
    sql(
        s,
        "UPDATE attachments SET value=? WHERE id=?",
        (encode(v)?, id),
    )?;
    Ok(())
}
#[pyfunction]
pub(crate) fn attachment_finish_prepare<'p>(s: &O<'p>, cid: &O<'p>, id: &O<'p>) -> PyResult<D<'p>> {
    let v = attachment_upload_read(s, cid, id)?;
    if !key(&v, "state")?.eq("complete")? && !key(&v, "received")?.eq(key(&v, "size")?)? {
        return Err(err(
            s.py(),
            "conflict",
            "Upload all attachment bytes before finishing",
        ));
    }
    Ok(v)
}
#[pyfunction]
pub(crate) fn attachment_remove_prepare(s: &O<'_>, cid: &O<'_>, id: &O<'_>) -> PyResult<()> {
    let r = one(s, "SELECT conversation FROM attachments WHERE id=?", (id,))?;
    if r.is_none() || !r.get_item(0)?.eq(cid)? {
        return Err(err(s.py(), "target_gone", "This attachment is unavailable"));
    }
    for r in rows(s,"SELECT value FROM cards WHERE conversation=? AND json_extract(value,'$.type')='answer' AND json_extract(value,'$.role')='user'",(cid,))?{
        if key(&decode(r.get_item(0)?)?,"attachments")?.contains(id)?{
            return Err(err(s.py(),"conflict","This immutable attachment belongs to a sent message"))
        }
    }
    Ok(())
}
#[pyfunction]
pub(crate) fn attachment_remove(s: &O<'_>, id: &O<'_>) -> PyResult<()> {
    sql(s, "DELETE FROM attachments WHERE id=?", (id,))?;
    Ok(())
}
