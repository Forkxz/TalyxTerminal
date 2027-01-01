"""Defensive original ZIP lexical/inventory differential on disposable archives."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import random
import stat
import sys
import tempfile
import warnings
import zipfile
from unittest.mock import patch

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT))
from host.zip_safety import validate_zip_member_path,scan_zip_entries,_unicode_case
from host.module_packages import extract_safe_zip
from host.migration.archive import build_archive_zip,inspect_and_stage_zip
from host.native_catalog import NativeCatalog,NativeCatalogUnavailable
from host.files import platform_locale_files
from talyx_sdk import i18n
from talyx_sdk.errors import ContractError

BINARY=Path(os.environ["TALYX_HOST_CATALOG_TEST_BINARY"]).resolve()
SHA=hashlib.sha256(BINARY.read_bytes()).hexdigest()
SYMLINK=(stat.S_IFLNK|0o777)<<16

def outcome(fn):
    try:return ("ok",fn())
    except ContractError as exc:return ("error",exc.to_dict())
    except (OSError,ValueError,RuntimeError) as exc:return ("exception",type(exc).__name__,str(exc))

def match(a,b,label):
    assert a==b,(label,a,b)

def member_oracle(engine,dest):
    names=[
        "","/","\\","C:/x","c:\\x","C:foo","1:foo","a:b","a\0b","a/./b","a/../b","../x",
        "x/..foo","x/.foo","a..b","foo.","foo ","a/dir. /x","NUL","nul.txt","con..","CON.txt",
        "COM1","com9.txt","COM0","COM10","LPT1","lpt9 .txt","PRN","AUX","COM1 .x","NUL./x",
        "a\\b//c/","dir\\","a////b","trail/dir/","escape/child","inside/child","loop/child",
        "中文/文件.txt","é","e\u0301","É","K","K","k","İ","i\u0307","I","ı","Σ","σ","ς","ΟΣ","Οσ","Ος",
        "Straße","STRASSE","ß","ſ","ẞ","ﬃ","FFI","a\u200dΣ","🎯","𐐀","𐐨","á/../b","中文/CON.txt",
        "中文/坏. ","中文/ADS:foo","é\\x//a","é/escape","a\nname","a\tname","a\x01b","a"*256,
    ]
    rng=random.Random(6001)
    pieces=["a","b","C","COM2","NUL.txt","..",".","中文","K","Σ","ς","İ","ı","é","e\u0301","🎯","dir.","x ","a:b",""]
    for i in range(1230):
        name=rng.choice(["","/","\\","C:/",""]) + rng.choice(["/","//","\\"]).join(rng.choice(pieces) for _ in range(rng.randint(1,5)))
        names.append(name)
    names=list(dict.fromkeys(names))
    counts={"ok":0,"error":0,"exception":0}
    for lang in ["en","zh-CN"]:
        i18n.configure(platform_locale_files(),lang)
        for name in names:
            a=outcome(lambda:validate_zip_member_path(name,dest,error_code="fixture_invalid"))
            b=outcome(lambda:validate_zip_member_path(name,dest,error_code="fixture_invalid",native=engine))
            match(a,b,(lang,repr(name)))
            counts[a[0]]+=1
    i18n.configure(platform_locale_files(),"en")
    print("PASS actual original member lexical/physical oracle",len(names),"unique names, two languages",json.dumps(counts,sort_keys=True),flush=True)
    # Strict selected unsupported noncanonical JSON strings and bad Unicode
    # scope, rather than native reinterpretation or acceptance.
    bad=outcome(lambda:validate_zip_member_path("\ud800",dest,native=engine))
    assert bad[0]!="ok"
    bad=engine.zip_member("中文",{"relative":"other","lower":"other","upperStems":["other"]})
    assert bad=={"kind":"unsupported"}

def info(name,attr=0,size=0):
    result=zipfile.ZipInfo(name);result.external_attr=attr;result.file_size=size
    return result

def write_zip(path,entries):
    with warnings.catch_warnings():
        warnings.filterwarnings("ignore",category=UserWarning,message="Duplicate name")
        with zipfile.ZipFile(path,"w",compression=zipfile.ZIP_STORED) as z:
            for name,attr,data in entries:
                item=info(name,attr);item.create_system=3
                z.writestr(item,data)
    return path

def scan_values(archive,dest,limit,native=None,custom=None):
    records=scan_zip_entries(archive,dest,max_files=limit,error_code="fixture_invalid",
                             too_many_files_message=custom,native=native)
    return [(r.filename,rel,str(target),r.file_size,r.is_dir(),r.external_attr) for r,rel,target in records]

def inventory_oracle(engine,base,dest):
    fixtures=[
        (["a","b","c"],3),(["a","a"],4),(["x","X"],4),(["a//b","a\\b"],4),(["/","\\","safe"],3),
        (["K","K"],4),(["ΟΣ","Ος"],4),(["Σ","σ"],4),(["Σ","ς"],4),(["İ","i\u0307"],4),
        (["Straße","STRASSE"],4),(["é","e\u0301"],4),(["中文/a","中文/A"],4),(["a/","a"],4),
        (["escape/first","NUL.txt"],4),(["escape/first","escape/first"],4),(["inside/first","inside/first"],4),
        (["safe","../danger","CON.txt"],4),(["CON.txt","../danger"],4),(["CON.txt","safe"],1),
        (["safe","dir\\","dir/"],4),(["safe","root:ads","trailing."],4),(["/","C:/absolute"],4),
    ]
    rng=random.Random(6021)
    pool=["a","A","x/y","x\\y","x//y","K","K","Σ","σ","ς","ΟΣ","Ος","é","e\u0301","中文","中文/CON.txt",
          "CON.txt","LPT1","dir/","dir\\","../escape","escape/file","inside/file","a:stream","a.","a ","/","\\","C:/x"]
    for _ in range(180):
        ns=[rng.choice(pool) for _ in range(rng.randint(1,7))]
        fixtures.append((ns,rng.randint(0,8)))
    cases=[]
    for i,(names,limit) in enumerate(fixtures):
        path=write_zip(base/f"inventory-{i}.zip",[(n,0,bytes([j])) for j,n in enumerate(names)])
        cases.append((path,limit))
    cases.append((write_zip(base/"symlink-first.zip",[("/",SYMLINK,b"fixture"),("../outside",0,b"x")]),4))
    cases.append((write_zip(base/"later-symlink.zip",[("escape/first",0,b"x"),("x",SYMLINK,b"fixture")]),4))
    cases.append((write_zip(base/"directory-size.zip",[("dir/",0,b"123"),("dir\\",0,b"456")]),4))
    counts={"ok":0,"error":0,"exception":0}
    for lang in ["en","zh-CN"]:
        i18n.configure(platform_locale_files(),lang)
        for path,limit in cases:
            with zipfile.ZipFile(path) as z:
                match(outcome(lambda:scan_values(z,dest,limit)),outcome(lambda:scan_values(z,dest,limit,engine)),(lang,path.name))
                a=outcome(lambda:scan_values(z,dest,limit));counts[a[0]]+=1
        # Original custom count diagnostic before any entry.
        with zipfile.ZipFile(cases[-3][0]) as z:
            match(outcome(lambda:scan_values(z,dest,0,custom="fixture custom count")),
                  outcome(lambda:scan_values(z,dest,0,engine,"fixture custom count")),"custom count")
    i18n.configure(platform_locale_files(),"en")
    print("PASS actual original central-directory inventories and first lexical/collision/physical error",len(cases),"real ZIPs, two languages",json.dumps(counts,sort_keys=True),flush=True)

def count_and_size(engine,base,dest):
    # Actual module central directory count boundaries with no large content.
    for count in (5000,5001,50000,50001):
        path=base/f"count-{count}.zip"
        if not path.exists():
            with zipfile.ZipFile(path,"w",compression=zipfile.ZIP_STORED) as z:
                for i in range(count):z.writestr(f"dir/{i}.txt",b"")
        limit=5000 if count<=5001 else 50000
        with zipfile.ZipFile(path) as z:
            a=outcome(lambda:scan_values(z,dest,limit));b=outcome(lambda:scan_values(z,dest,limit,engine))
            match(a,b,("actual central directory count",count))
            assert (a[0]=="ok")== (count<=limit)
            if a[0]=="ok":assert len(a[1])==count
        print("PASS actual ZIP central directory count",count,"limit",limit,"accepted",count<=limit,flush=True)
    # Synthetic exact ZIP64 metadata-only ceiling; no huge file or data.
    class MetadataOnly:
        def infolist(self):
            return [info("a",0,(1<<64)-1),info("b",0,(1<<64)-1),info("c",0,-9),info("d/",0,999)]
    match(outcome(lambda:scan_values(MetadataOnly(),dest,4)),outcome(lambda:scan_values(MetadataOnly(),dest,4,engine)),"wide metadata")
    result=engine.zip_scan(4,4,[{"member":v.filename,"case":_unicode_case(v.filename),
        "externalAttr":v.external_attr,"fileSize":v.file_size,"directory":v.is_dir()} for v in MetadataOnly().infolist()])
    assert result["declaredTotal"]==2*((1<<64)-1)
    print("PASS synthetic ZIP64 metadata sum",result["declaredTotal"],"negative clamped, directory omitted; no huge contents",flush=True)
    path=write_zip(base/"size-boundary.zip",[("x",0,b"abcdef"),("dir/",0,b"more")])
    for native in (None,engine):
        out=base/("size-default" if native is None else "size-native")
        with patch("host.module_packages.MAX_UNZIPPED_BYTES",5):
            result=outcome(lambda:extract_safe_zip(path,out,native=native))
            assert result[0]=="error" and "limit" in result[1]["message"] and not out.exists()
        with patch("host.module_packages.MAX_ZIP_BYTES",path.stat().st_size-1):
            result=outcome(lambda:extract_safe_zip(path,out,native=native))
            assert result[0]=="error" and "limit" in result[1]["message"] and not out.exists()
    print("PASS actual original compressed and declared size limits refuse before extraction (small fixture limits)",flush=True)

def forged_results(engine,base,dest):
    cases=[
        ("reserved",["CON.txt"],[{"index":0,"kind":"ok","relative":"CON.txt"}],1),
        ("trailing",["bad."],[{"index":0,"kind":"ok","relative":"bad."}],1),
        ("relative",["a"],[{"index":0,"kind":"ok","relative":"b"}],1),
        ("duplicate",["a","a"],[{"index":0,"kind":"ok","relative":"a"},{"index":1,"kind":"ok","relative":"a"}],2),
        ("case",["K","K"],[{"index":0,"kind":"ok","relative":"K"},{"index":1,"kind":"ok","relative":"K"}],2),
        ("skip",["a"],[{"index":0,"kind":"skip"}],0),
        ("total",["a"],[{"index":0,"kind":"ok","relative":"a"}],0),
        ("omission",["a","b"],[{"index":0,"kind":"ok","relative":"a"}],1),
        ("index",["a"],[{"index":1,"kind":"ok","relative":"a"}],1),
        ("false-collision",["a"],[{"index":0,"kind":"duplicate","relative":"a"}],None),
        ("outside",["escape/child"],[{"index":0,"kind":"ok","relative":"escape/child"}],1),
    ]
    for label,names,plans,total in cases:
        path=write_zip(base/f"forged-{label}.zip",[(n,0,b"x") for n in names])
        result={"kind":"scan","plans":plans,"declaredTotal":total}
        out=base/f"forged-extract-{label}"
        if label=="outside":
            out.mkdir();(out/"escape").symlink_to(dest/"escape",target_is_directory=True)
        with patch.object(engine,"request",return_value=result):
            a=outcome(lambda:extract_safe_zip(path,out,native=engine))
            assert a[0]!="ok",(label,a)
            if label=="outside":
                assert [x.name for x in out.iterdir()]==["escape"] and not list((dest/"escape").iterdir())
            else:assert not out.exists(),(label,a)
    link=write_zip(base/"forged-link.zip",[("link",SYMLINK,b"x")])
    with patch.object(engine,"request",return_value={"kind":"scan","plans":[{"index":0,"kind":"ok","relative":"link"}],"declaredTotal":1}):
        assert outcome(lambda:extract_safe_zip(link,base/"forged-link-out",native=engine))[0]!="ok"
    print("PASS 12 forged native ok/skip/path/duplicate/case/symlink/size/index/omission plans cannot admit extraction",flush=True)

def config_oracle(engine,base):
    src=base/"cfg-src";(src/"platform").mkdir(parents=True)
    value=b'{"global":{"fixture":"static"},"workspaces":{}}'
    (src/"platform/settings.json").write_bytes(value)
    good=base/"cfg-good.zip"
    build_archive_zip(src,{"platformFormatVersion":2,"modules":{},"includedPlatformExtras":[]},good)
    tamper=base/"cfg-tamper.zip"
    with zipfile.ZipFile(good) as a,zipfile.ZipFile(tamper,"w") as b:
        for v in a.infolist():b.writestr(v,b'{"different":true}' if v.filename=="platform/settings.json" else a.read(v))
    unsafe=base/"cfg-unsafe.zip"
    with zipfile.ZipFile(good) as a,zipfile.ZipFile(unsafe,"w") as b:
        for v in a.infolist():b.writestr(v,a.read(v))
        b.writestr("../fixture-escape.txt",b"isolated test")
    # Synthetic marker is not a credential or real vault. Native lexical
    # success must not bypass original Python forbidden profile entry and
    # manifest-content path validation.
    forbidden=base/"cfg-forbidden-vault.zip";marker=b"fixture-not-a-secret"
    with zipfile.ZipFile(forbidden,"w") as z:
        z.writestr("platform/secrets.enc",marker)
        z.writestr("talyx-profile.json",json.dumps({"schemaVersion":1,"files":{"platform/secrets.enc":hashlib.sha256(marker).hexdigest()}}))
    bad_manifest=base/"cfg-unsafe-manifest-key.zip"
    with zipfile.ZipFile(bad_manifest,"w") as z:
        z.writestr("talyx-profile.json",json.dumps({"schemaVersion":1,"files":{"../fixture-escape-key.txt":"0"*64}}))
    seen=[];real=engine.request
    def observe(op,payload):
        if op.startswith("zip-"):
            assert op=="zip-scan" and set(payload)=={"count","maxFiles","entries"}
            assert all(set(row)=={"member","case","externalAttr","fileSize","directory"} for row in payload["entries"])
            seen.append(copy_metadata(payload))
        return real(op,payload)
    def copy_metadata(payload):
        return json.loads(json.dumps(payload))
    with patch.object(engine,"request",side_effect=observe):
        for path in (good,tamper,unsafe,forbidden,bad_manifest):
            dest=base/f"cfg-default-{path.stem}"
            selected=base/f"cfg-native-{path.stem}"
            a=outcome(lambda:inspect_and_stage_zip(path,dest))
            b=outcome(lambda:inspect_and_stage_zip(path,selected,native=engine))
            match(a,b,path.name)
            if path==good:
                assert a[0]=="ok" and (selected/"platform/settings.json").read_bytes()==value
            else:assert a[0]!="ok"
    assert len(seen)==5 and not (base/"fixture-escape.txt").exists() and not (base/"fixture-escape-key.txt").exists()
    print("PASS actual original disposable configuration scan, exact profile/bytes, checksum/unsafe path/forbidden vault/unsafe manifest-key refusal and only central directory metadata sent",flush=True)

def legacy_catalog(engine,base):
    # The original direct Catalog.install ZIP path predates Host package
    # staging. Exercise its real selected scan too (no business worker).
    from host.catalog import Catalog
    from tests.platform.harness import prepare
    source=prepare(base/"legacy-source",("late",))/"late"
    good=base/"legacy-good.zip"
    with zipfile.ZipFile(good,"w") as z:
        for path in sorted(source.rglob("*")):
            if path.is_file() and "__pycache__" not in path.parts:
                z.write(path,"late/"+path.relative_to(source).as_posix())
    bad=base/"legacy-unsafe.zip";bad.write_bytes(good.read_bytes())
    with zipfile.ZipFile(bad,"a") as z:z.writestr("../fixture-legacy-escape.txt",b"fixture")
    observed=[];real=engine.request
    def observe(op,payload):
        if op=="zip-scan":observed.append(payload)
        return real(op,payload)
    snapshots=[]
    for label,native in (("default",None),("selected",engine)):
        root=base/label
        for name in ("official","installed"): (root/name).mkdir(parents=True)
        catalog=Catalog(root/"official",root/"installed",root/"modules.json",root/"envs",native=native)
        from contextlib import nullcontext
        with (patch.object(engine,"request",side_effect=observe) if native is not None else nullcontext()):
            result=outcome(lambda:catalog.install(bad))
            assert result[0]=="error" and result[1]["code"]=="invalid_module" and "writes outside" in result[1]["message"]
            assert not catalog.modules and not list((root/"installed").iterdir())
            item=catalog.install(good);assert item.id=="late" and item.directory==root/"installed"/"late"
        assert (item.directory/"backend/entry.py").read_bytes()==(source/"backend/entry.py").read_bytes()
        snapshots.append((result,item.manifest,item.contract))
    match(snapshots[0],snapshots[1],"legacy direct original Catalog.install")
    assert len(observed)==2 and all(set(req)=={"count","maxFiles","entries"} for req in observed)
    print("PASS genuine original direct Catalog.install ZIP path lexical rejection and exact admitted static module, no worker",flush=True)

def main():
    with tempfile.TemporaryDirectory(prefix="talyx-zip-plan-") as path:
        root=Path(path);dest=root/"dest";dest.mkdir();outside=root/"outside";outside.mkdir()
        (dest/"escape").symlink_to(outside,target_is_directory=True)
        (dest/"internal").mkdir();(dest/"inside").symlink_to(dest/"internal",target_is_directory=True)
        (dest/"loop").symlink_to(dest/"loop")
        # Build separate mode fixtures; no extraction to outside or user paths.
        for persistent in (False,True):
            mode="persistent" if persistent else "one-shot";base=root/mode;base.mkdir()
            engine=NativeCatalog(BINARY,SHA,persistent=persistent)
            try:
                member_oracle(engine,dest);inventory_oracle(engine,base,dest)
                count_and_size(engine,base,dest);forged_results(engine,base,dest);config_oracle(engine,base);legacy_catalog(engine,base)
                print("PASS exact original ZIP safety differential",mode,flush=True)
            finally:engine.close()
        assert not list(outside.iterdir())

if __name__=="__main__":main()
