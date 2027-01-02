"""Actual original LanguageServer domain, no subprocess or real project data."""
import hashlib
import json
import os
import sys
import tempfile
from pathlib import Path

from modules.developer.backend.language.native_state import native_language
from modules.developer.backend.language.server import Connection, LanguageServer

artifact = Path(sys.argv[1]).resolve(strict=True)
digest = hashlib.sha256(artifact.read_bytes()).hexdigest()
prefix = "TALYX_DEVELOPER_LANGUAGE_"
os.environ[prefix + "NATIVE"] = str(artifact)
os.environ[prefix + "NATIVE_SHA256"] = digest
for gate, expected in (("no", digest), ("yes", "0" * 64)):
    os.environ[prefix + "DISPOSABLE"] = gate
    os.environ[prefix + "NATIVE_SHA256"] = expected
    native_language.cache_clear()
    try:
        native_language()
    except RuntimeError:
        pass
    else:
        raise AssertionError("Wrong gate or digest loaded")
os.environ[prefix + "DISPOSABLE"] = "yes"
os.environ[prefix + "NATIVE_SHA256"] = digest
native_language.cache_clear()
native = native_language()
assert native.abi_version() == 2
with tempfile.TemporaryDirectory() as name:
    def new_server():
        return LanguageServer(key="fixture", interpreter="fixture-python", stamp="1", command=[],
                              directory=Path(name), environment={})
    original, migrated = new_server(), new_server()
    assert migrated.native_state is native
    original.native_state = None
    roots = {
        "file:///C%3A/测试": {"declared": True, "paths": ["a"], "mode": "strict"},
        "file:///C%3A/测试/Nested": {"declared": False, "paths": ["b"], "mode": "basic"},
        "file:///C%3A/É": {"declared": True, "paths": ["c"], "mode": "all"},
        "file:///C%3A/\ud800": {"declared": False, "paths": ["d"], "mode": "off"},
    }
    for server in (original, migrated):
        server.roots.update(roots)
    scopes = [None, "", "file:///c:/测试/NESTED/file.py", "file:///c:/é/子", "file:///c:/\ud800", "file:///other", *roots]
    sections = ["python", "python.analysis", "basedpyright", "basedpyright.analysis", "other", None, []]
    cases = 0
    for scope in scopes:
        for section in sections:
            def outcome(server):
                try:
                    return ("value", server.settings(scope, section))
                except Exception as error:
                    return ("error", type(error).__name__)
            assert outcome(original) == outcome(migrated), (scope, section)
            cases += 1
    # Sequence is original Python int, including values above u64, and IDs
    # remain opaque original Python objects, not encoded into narrowed types.
    migrated.sequence = 2**80
    a, b = Connection(None), Connection(None)
    aid, bid = native.register(migrated, (a, "id")), native.register(migrated, (b, "id"))
    assert (aid, bid) == (2**80 + 1, 2**80 + 2)
    assert native.cancel_id(migrated, a, "id") == aid
    assert native.cancel_id(migrated, b, "id") == bid
    native.finish_release(migrated, a)
    assert set(migrated.pending) == {bid}
print(json.dumps({"exactOriginalSettingsCases": cases, "exactOpaqueIdAndSequence": True,
                  "wrongGateAndDigestRefused": True, "actualOriginalLanguageServerSelected": True}))
