"""Strict module-local native bundle parsing/failure before Developer project IO."""
import hashlib
import json
from pathlib import Path
from types import SimpleNamespace

import pytest
from modules.developer.backend import native_bundle as bundle

@pytest.fixture
def fixture(tmp_path, monkeypatch):
    for key in (bundle.MANIFEST_ENV,bundle.DIGEST_ENV,bundle.GATE_ENV):
        monkeypatch.delenv(key,raising=False)
    for domain in bundle.DOMAINS:
        prefix=bundle.domain_prefix(domain)
        for key in (prefix,prefix+"_SHA256",prefix.removesuffix("_NATIVE")+"_DISPOSABLE"):
            monkeypatch.delenv(key,raising=False)
    bundle.native_bundle.cache_clear()
    assert bundle.native_bundle() is None
    root=tmp_path/"fixture-bundle";root.mkdir()
    members={}
    for domain,(abi,kind) in bundle.DOMAINS.items():
        filename=bundle.artifact_name(domain)
        content=("fixture-"+domain).encode()
        (root/filename).write_bytes(content)
        members[domain]={"file":filename,"abi":abi,"kind":kind,"sha256":hashlib.sha256(content).hexdigest(),
                         "crateTree":"1"*40,"cargoLockSha256":"2"*64}
    value={"schemaVersion":1,"moduleId":"developer","source":{"commit":"3"*40,"tree":"4"*40,"profile":"dev","rustTarget":"x86_64-unknown-linux-gnu"},
           "target":bundle.TARGET,"domains":members}
    path=root/bundle.MANIFEST_NAME
    def select(manifest):
        payload=json.dumps(manifest,sort_keys=True).encode()
        path.write_bytes(payload)
        monkeypatch.setenv(bundle.MANIFEST_ENV,str(path))
        monkeypatch.setenv(bundle.DIGEST_ENV,hashlib.sha256(payload).hexdigest())
        monkeypatch.setenv(bundle.GATE_ENV,"yes")
        bundle.native_bundle.cache_clear()
    select(value)
    yield root,value,select
    bundle.native_bundle.cache_clear()

def test_all_five_exact_settings_and_default_off(fixture):
    root,value,_=fixture
    selected=bundle.native_bundle()
    assert selected["source"]==value["source"] and set(selected["settings"])==set(bundle.DOMAINS)
    for domain in bundle.DOMAINS:
        assert bundle.domain_settings(domain)==(str(root/bundle.artifact_name(domain)),value["domains"][domain]["sha256"],"yes")

@pytest.mark.parametrize("fault", ["missing", "missing_artifact", "mixed", "abi", "target", "escape", "digest", "manifest", "gate", "symlink", "duplicate"])
def test_bundle_refuses_partial_untrusted_or_wrong_target_before_developer_io(fixture,tmp_path,monkeypatch,fault):
    root,value,select=fixture
    if fault=="missing":value["domains"].pop("journal");select(value)
    elif fault=="missing_artifact":(root/bundle.artifact_name("journal")).unlink()
    elif fault=="mixed":monkeypatch.setenv(bundle.domain_prefix("storage"),"/not-a-real-deployment")
    elif fault=="abi":value["domains"]["storage"]["abi"]=999;select(value)
    elif fault=="target":value["target"]={**bundle.TARGET,"pythonAbi":"cpython-999"};select(value)
    elif fault=="escape":value["domains"]["storage"]["file"]="../other.so";select(value)
    elif fault=="digest":(root/bundle.artifact_name("storage")).write_bytes(b"wrong")
    elif fault=="manifest":monkeypatch.setenv(bundle.DIGEST_ENV,"0"*64)
    elif fault=="gate":monkeypatch.delenv(bundle.GATE_ENV)
    elif fault=="duplicate":
        path=root/bundle.MANIFEST_NAME
        raw=b'{"schemaVersion":1,"schemaVersion":1}'
        path.write_bytes(raw);monkeypatch.setenv(bundle.DIGEST_ENV,hashlib.sha256(raw).hexdigest())
    elif fault=="symlink":
        member=root/bundle.artifact_name("storage")
        real=tmp_path/"synthetic-file"
        member.rename(real);member.symlink_to(real)
    bundle.native_bundle.cache_clear()
    from modules.developer.backend.app import Developer
    data=tmp_path/"must-not-create";modules=tmp_path/"modules";user=tmp_path/"user"
    with pytest.raises((RuntimeError,OSError)):Developer(SimpleNamespace(),{"dataDir":str(data),"modulesDir":str(modules),"userDir":str(user)})
    assert not data.exists()
