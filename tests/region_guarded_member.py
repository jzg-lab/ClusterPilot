"""Non-root B or C in a transient systemd scope. Input and output use a private pipe."""
import hashlib
import http.client
import json
import os
from pathlib import Path
import re
import secrets
import socket
import ssl
import subprocess as sp
import sys
import tempfile
import time
from urllib import request, error
import uuid

LOOP = "127.0.0.1"


def report(**info):
    print(json.dumps(info), flush=True)


def check(b, reason):
    if not b:
        raise ValueError(reason)


def rows(path):
    if not Path(path).exists():
        return []
    return [json.loads(line) for line in Path(path).read_bytes().splitlines()]


def read(port):
    with socket.create_connection((LOOP, port), timeout=.5):
        return True


def wait(operation):
    end = time.monotonic() + 10
    while time.monotonic() < end:
        try:
            if operation():
                return
        except (OSError, sp.SubprocessError):
            pass
        time.sleep(.15)
    raise TimeoutError("unavailable")


def output(*args):
    return sp.run(args, stdin=sp.DEVNULL, capture_output=True, timeout=7, check=True).stdout


def stop(p):
    if p.poll() is None:
        p.terminate()
        try:
            p.wait(timeout=2)
        except sp.TimeoutExpired:
            p.kill()
            p.wait(timeout=3)


class LocalTLS(http.client.HTTPSConnection):
    def connect(self):
        raw = socket.create_connection((LOOP, self.port), timeout=3)
        self.sock = self._context.wrap_socket(raw, server_hostname=self.host)


def run(tmp, cfg, jobs):
    role = cfg["role"]
    network = cfg["network"]
    base = Path(cfg["release"])
    check(os.geteuid() and role in ("B","C") and re.fullmatch(r"cp-lab-[0-9a-f]{16}", network)
          and re.fullmatch(r"/opt/clusterpilot-releases/trial-guarded-[a-f0-9]{8}", str(base))
          and base.resolve() == base and base.stat().st_uid == 0 and not base.stat().st_mode & 0o022,
          "invalid trial")
    os.chdir(tmp)
    check(output("sha256sum", "--version"), "no check tool")
    sp.run(["sha256sum","-c","--quiet","SHA256SUMS"], cwd=base, capture_output=True, check=True)
    for k in ("management","proxy","local","relay","rpc","forward"):
        check(1024 < cfg[k] < 65536, "bad port")
    dest = role == "C"
    app = base / "clusterpilot-node"
    go = base / "clusterpilot"
    device = base / "clusterpilot-device"
    core = "/opt/clusterpilot-member/easytier-core" if dest else "/opt/clusterpilot/bin/easytier-core"
    cli = "/opt/clusterpilot-standby/easytier-cli" if dest else "/opt/clusterpilot/bin/easytier-cli"
    if dest and not os.access(cli, os.X_OK):
        cli = str(base / "easytier-cli")
    Path("authority").write_text(cfg["authority"])
    output(device, "enroll", "device", network, role, "authority")
    Path("admin").write_text(secrets.token_hex(32))
    Path("owner").write_text(secrets.token_hex(32))
    Path("registered").write_text(secrets.token_hex(32))
    Path("service").write_text(cfg["service"])
    Path("tls.key").write_text(cfg["tls_key"])
    Path("tls.pem").write_text(cfg["pem"])
    Path("target.pem").write_text(cfg["target_pem"])
    pin = dict(directory=tmp+"/device", network=network, authority=cfg["authority"])
    mgmt = cfg["management"]
    node = dict(node=role, listen=f"{LOOP}:{mgmt}", version=3 if dest else 2, key_file="tls.key",
                cert_file="tls.pem", audit_file="node.jsonl",
                callers=[dict(source="A",agent="controller",token_file="admin",read_hostname=True)])
    if dest:
        key = output(go, "read-keygen", "seed").decode().strip()
        node["callers"].append(dict(source="B",agent="observer",token_file="service",read_hostname=True,
                                    read_resources=True,require_deadline=True,read_window_key=key))
        node["device_reads"] = dict(**pin, listen=mgmt, shared=True, source="B")
    else:
        node["device_client"] = dict(**pin, listen=cfg["proxy"], target="C",remote=f"{LOOP}:{cfg['forward']}")
        Path("agent").write_text(secrets.token_hex(32))
        Path("caller.json").write_text(json.dumps(dict(source="B", audit_file="source.jsonl",
            listen=f"{LOOP}:{cfg['local']}",agents=dict(observer=dict(token_file="agent",nodes=["C"],resource_nodes=["C"])),
            nodes=dict(C=dict(endpoint=f"https://trial-c.invalid:{cfg['proxy']}",private_ip=LOOP,
                              ca_file="target.pem",agent_token_files=dict(observer="service"))))))
    Path("node.json").write_text(json.dumps(node))
    Path("mesh.toml").write_text('instance_id = "' + str(uuid.uuid4()) + '"\n')
    mesh = [core,"-c",tmp+"/mesh.toml","--instance-name",network,"--network-name",network,
            "--bind-device","false","--hostname",role,"--no-tun","--secure-mode","true",
            "--private-mode","true","--disable-ipv6","--disable-upnp","--disable-p2p",
            "--disable-udp-hole-punching","--disable-tcp-hole-punching","--disable-kcp-input",
            "--disable-quic-input","--stun-servers","--stun-servers-v6","--accept-dns","false",
            "--rpc-portal",f"{LOOP}:{cfg['rpc']}","--ipv4",cfg["ip"]+"/24","--no-listener",
            "--tcp-whitelist",str(mgmt),"--credential-file",tmp+"/members.json",
            "--peers",f"tcp://{cfg['remote']}:{cfg['relay']}"]
    if not dest:
        mesh += ["--port-forward", f"tcp://{LOOP}:{cfg['forward']}/{cfg['other_ip']}:{cfg['target']}"]

    def launch(tag,args,**env):
        if tag in jobs:
            stop(jobs[tag])
        jobs[tag]=sp.Popen(args,stdin=sp.DEVNULL,stdout=sp.DEVNULL,stderr=sp.DEVNULL,
                           env=dict(PATH="/usr/bin:/bin",HOME=tmp,**env))

    def rpc(cmd):
        return json.loads(output(cli,"-p",f"{LOOP}:{cfg['rpc']}","-o","json",cmd))

    def start():
        launch("mesh",mesh,ET_NETWORK_SECRET=cfg["secret"],ET_LOCAL_PRIVATE_KEY=cfg["key"])
        launch("node",[app,"node.json"])
        if not dest:
            launch("go",[go,"controller","caller.json"])
        wait(lambda:read(mgmt) and (dest or read(cfg["local"])) and bool(rpc("node")))
        check(all(p.poll() is None for p in jobs.values()),"early exit")

    def decide(data):
        endpoint = dict(endpoint=f"https://trial-{role.lower()}.invalid:{mgmt}",private_ip=LOOP,ca_file="tls.pem")
        plan = dict(audit_file="admin.jsonl",inventory_token_file="owner",listen=f"{LOOP}:{cfg['admin']}",
                    nodes={role:dict(**endpoint, token_file="admin")})
        if "roster" in data:
            Path("update").write_text(data["roster"])
            plan["device_roster"]=dict(file=tmp+"/update",recipients=[role])
        else:
            check(dest,"C only")
            plan["read_window_seed_file"]="seed"
            plan["nodes"]["B"]=dict(**endpoint, token_file="registered")
            plan["read_windows"]=[dict(source="B",node="C",agent="observer",version=3,
                                       read_hostname=True,read_resources=True,withdraw=data["withdraw"])]
        Path("admin.json").write_text(json.dumps(plan))
        before=len(rows("admin.jsonl"))
        launch("admin",[go,"controller","admin.json"])
        wait(lambda:len(rows("admin.jsonl"))>before)
        stop(jobs.pop("admin"))
        event=rows("admin.jsonl")[-1]
        rid=event["request_id"]
        matches=[r for r in rows("node.jsonl") if r["request_id"]==rid]
        check(len(matches)==1,"no target decision")
        row=matches[0]
        if "roster" in data and event["result"]=="ok":
            check(event["device_roster"]==row["roster"],"wrong receipt")
        report(request_id=rid,result=event["result"],target=row["result"],version=row.get("roster",{}).get("version"))

    def verify_entry(actor):
        ctx = ssl.create_default_context(cafile="tls.pem")
        conn = LocalTLS("trial-c.invalid",mgmt,context=ctx,timeout=4)
        rid=secrets.token_hex(16)
        token=Path("admin" if actor=="A" else "service").read_text()
        try:
            conn.request("GET","/v1/hostname",headers={"Authorization":"Bearer "+token,
                "X-Request-ID":rid,"X-ClusterPilot-Deadline-Ms":str(int(time.time()*1000)+6000)})
            res=conn.getresponse()
            body=json.loads(res.read())
            row=rows("node.jsonl")[-1]
            check(row["request_id"]==rid and row["source"]==actor and
                  (actor=="A")==bool(row.get("sampled_at"))==bool(body.get("hostname")),"wrong entry result")
            report(request_id=rid,status=res.status,result=row["result"])
        finally:
            conn.close()

    def summary(row):
        out={k:row.get(k) for k in ("source","node","agent","action","result","request_id","sampled_at","device_version","failure_phase")}
        sample=row.get(row["action"])
        out["digest"]=hashlib.sha256(json.dumps(sample,sort_keys=True).encode()).hexdigest() if sample else None
        return out

    start()
    report(stage="ready",contact=True,rpc=True,app=True)
    for line in sys.stdin:
        if line.strip()=="exit":
            return
        data=json.loads(line)
        cmd=data["cmd"]
        if cmd=="key":
            report(public=Path("device/public.key").read_text())
        elif cmd=="decide":
            decide(data)
        elif cmd=="route":
            peers, routes=rpc("peer"),rpc("route")
            other="B" if dest else "C"
            via=any(h["hostname"]==other and h["next_hop_hostname"]=="PublicServer_D" for h in routes)
            relayed=any(p["ipv4"]==cfg["other_ip"] and p["cost"]=="relay(2)" for p in peers)
            report(via_d=via and relayed,via=via,relayed=relayed,peer_count=len(peers),route_count=len(routes))
        elif cmd=="restart":
            for job in jobs.values():
                stop(job)
            start()
            report(restarted=True)
        elif cmd=="entry" and dest:
            verify_entry(data["actor"])
        elif cmd=="read" and not dest:
            action=data["action"]
            check(action in ("hostname","resources"),"action")
            response=request.Request(f"http://{LOOP}:{cfg['local']}/v1/nodes/C/{action}",
                                     headers={"Authorization":"Bearer "+Path("agent").read_text()})
            try:
                res=request.build_opener(request.ProxyHandler({})).open(response,timeout=12)
            except error.HTTPError as ex:
                res=ex
            with res:
                body=json.load(res)
            row=rows("source.jsonl")[-1]
            check(row["request_id"]==body["request_id"] and row.get("sampled_at")==body.get("sampled_at"),
                  "source receipt")
            report(row=summary(row))
        elif cmd=="match" and dest:
            report(rows=[summary(row) for row in rows("node.jsonl") if row["request_id"]==data["rid"]])
        else:
            raise ValueError("unsupported operation")


if __name__=="__main__":
    os.umask(0o077)
    procs={}
    try:
        with tempfile.TemporaryDirectory() as work:
            try:
                run(work,json.loads(sys.stdin.readline()),procs)
            finally:
                for p in procs.values():
                    stop(p)
        report(stage="clean")
    except Exception as e:
        tb=e.__traceback__
        while tb.tb_next:
            tb=tb.tb_next
        report(stage="error",category=type(e).__name__+" at "+str(tb.tb_lineno))
        sys.exit(1)
