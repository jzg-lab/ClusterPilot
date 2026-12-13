"""Isolated regional B/observer -> C with shared inbound TLS, D only relays."""
import argparse
from contextlib import ExitStack
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import secrets
import subprocess
import tempfile
import time

from device_links import Devices
from easytier_lab import Lab,check,wait_for
from easytier_regions import Worker,address


def run(lab, aliases, release):
    ips = {k:address(v) for k,v in aliases.items()}
    check(len(set(ips.values()))==3,"distinct B,C,D required")
    root = lab.directory
    devices = Devices(lab, ())
    base = "/opt/clusterpilot-relay"
    relay_cfg = dict(role="D", network=lab.network, ip=lab.ip["D"], own=ips["D"], remote=ips["C"],
                     core=base+"/easytier-core", cli=base+"/easytier-cli", native=True,
                     target=lab.target, rpc=lab.port(), listener=lab.port(), contacts={}, split=True,
                     extra_peers=[ips["B"]], second_origin=ips["B"], expected=[lab.ip["B"],lab.ip["C"]],
                     forward_only=True)
    relay=Worker(lab,"D",aliases["D"],relay_cfg)
    check(relay.call("members")["empty"],"unexpected D device membership")
    relay.call("open")
    service=secrets.token_hex(32)
    sites={}
    for role,other in (("C","B"),("B","C")):
        cn=f"trial-{role.lower()}.invalid"
        subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN="+cn,
                        "-addext","subjectAltName=DNS:"+cn,"-keyout",role+".key","-out",role+".pem"],
                       check=True,cwd=root,capture_output=True)
        cfg=dict(guarded=True,role=role,network=lab.network,secret=lab.secret,ip=lab.ip[role],key=lab.keys[role],
                 other_ip=lab.ip[other],rpc=lab.port(),remote=ips["D"],native=True,contacts={},release=release,
                 service=service,authority=devices.public.read_text(),forward=lab.port(),local=lab.port(),admin=lab.port(),
                 management=lab.target if role=="C" else lab.port(),target=lab.target,proxy=lab.port(),
                 relay=relay.port if role=="C" else relay.local_port,
                 tls_key=(root/(role+".key")).read_text(),pem=(root/(role+".pem")).read_text(),
                 target_pem=(root/"C.pem").read_text())
        sites[role]=Worker(lab,role,aliases[role],cfg)

    def call(role,cmd,**data):
        return sites[role].call(json.dumps(dict(cmd=cmd,**data)),timeout=35)

    for name in sites:
        devices.keys[name]=call(name,"key")["public"]
    v1=devices.issue(1,["B","C"],["B"],ttl=604800)
    v2=devices.issue(2,["B","C"],[],ttl=604800)
    v3=devices.issue(3,["B","C"],["B"],ttl=604800)
    devices.no_signer()

    def decision(name, expected="ok", **data):
        reply=call(name,"decide",**data)
        check(reply["result"]==expected and reply["target"]==("ok" if expected=="ok" else "roster_unconfirmed"),
              "wrong recipient receipt")
        print(name,"decision",reply,flush=True)

    previous=None
    def paths():
        nonlocal previous
        states={r:call(r,"route") for r in sites}
        if states!=previous:
            print("routes",states,"D",relay.call("links"),flush=True)
            previous=states
        return all(s["via_d"] for s in states.values()) and relay.call("members")["empty"]

    def entries():
        for actor,expected in [("A",200),("B",403)]:
            reply=call("C","entry",actor=actor)
            check(reply["status"]==expected,"incorrect management grant")
            print("management",actor,reply,flush=True)

    seen=set()
    def sample(action,expect,version=1):
        for _ in range(3):
            check(paths(),"expected D at both endpoints")
            began=time.monotonic()
            r=call("B","read",action=action)["row"]
            elapsed=round(time.monotonic()-began,2)
            rid=r["request_id"]
            check(rid not in seen and r["agent"]=="observer" and r["source"]=="B","wrong principal")
            seen.add(rid)
            rows=call("C","match",rid=rid)["rows"]
            print("D",action,r["result"],rid,"seconds",elapsed,"phase",r["failure_phase"],
                  "target entries",[(e["result"],e["device_version"],bool(e["digest"])) for e in rows],flush=True)
            if r["result"]=="unreachable" and not rows and expect!="unreachable":
                time.sleep(2)
                continue
            check(r["result"]==expect and len(rows)==int(expect!="unreachable"),"result or audit")
            if rows:
                check(rows[0]["device_version"]==version and all(rows[0][k]==r[k] for k in
                    ("source","node","agent","action","result","request_id","sampled_at","digest")),"mismatched target")
            check(bool(r["sampled_at"])==bool(r["digest"])==(expect=="ok"),"missing or unexpected sample")
            return
        raise RuntimeError("no correlated response")

    def cold():
        start=time.monotonic()
        with ThreadPoolExecutor(2) as pool:
            check(all(r["restarted"] for r in pool.map(lambda name:call(name,"restart"),sites)),
                  "cold start")
        wait_for("both routes via D", paths,55)
        print("reconnected",round(time.monotonic()-start,3),flush=True)

    wait_for("both routes via D",paths,55)
    entries()
    for name in sites:
        decision(name,roster=v1.read_text())
    sample("hostname","read_window_missing")
    decision("C",withdraw=False)
    sample("resources","ok")
    cold()
    sample("hostname","ok")
    decision("C",roster=v2.read_text())
    time.sleep(1)
    sample("resources","unreachable")
    entries()
    decision("C","unconfirmed",roster=v1.read_text())
    decision("C",roster=v3.read_text())
    time.sleep(1)
    sample("hostname","unreachable")
    decision("B",roster=v3.read_text())
    sample("resources","ok",3)
    decision("C",withdraw=True)
    sample("hostname","read_window_withdrawn",3)
    cold()
    sample("resources","read_window_withdrawn",3)
    entries()
    print("shared listener regional verification passed",flush=True)


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ("source","target","standby","release"):
        parser.add_argument("--"+name,required=True)
    args=parser.parse_args()
    with ExitStack() as stack:
        run(Lab(stack,Path(stack.enter_context(tempfile.TemporaryDirectory()))),
            dict(B=args.source,C=args.target,D=args.standby),args.release)
