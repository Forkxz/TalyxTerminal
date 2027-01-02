"""Developer portal classification over already discovered, authorized metadata.

The original Developer still owns project/path discovery, manifest reads and
Host calls. Neither implementation may discover a path, open a module, or
execute an extension. Unicode casefold sort keys are prepared by the original
Python owner to preserve platform behavior exactly.
"""
from .documents.native_domain import native_domain


def catalog_python(registered, candidates, installed, source_ids):
    roots, module_ids = set(), set()
    local = []
    for index, row in enumerate(registered):
        roots.add(row["rootKey"])
        if row["moduleId"]:
            module_ids.add(row["moduleId"])
        local.append(("registered", index, row["lastOpened"], row["nameKey"]))
    for index, row in enumerate(candidates):
        if row["rootKey"] in roots or row["moduleId"] in source_ids:
            continue
        roots.add(row["rootKey"])
        module_ids.add(row["moduleId"])
        local.append(("candidate", index, row["lastOpened"], row["nameKey"]))
    local.sort(key=lambda item: (item[2], item[3]), reverse=True)
    external = [(row["nameKey"], i) for i, row in enumerate(installed) if row["moduleId"] not in module_ids]
    external.sort(key=lambda item:item[0])
    return {"local":[{"kind":kind, "index":index} for kind,index,_,_ in local],
            "external":[i for _,i in external]}


def catalog_plan(registered, candidates, installed, source_ids):
    native = native_domain()
    if native is not None:
        return native.portal_catalog(registered, candidates, installed, list(source_ids))
    return catalog_python(registered, candidates, installed, source_ids)
