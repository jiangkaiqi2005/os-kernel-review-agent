"""Exercise the real upload/retry/report endpoints with a local, deterministic model."""
import argparse
import io
import json
import os
import shutil
import socket
import subprocess
import tempfile
import threading
import time
import zipfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[1]
calls = []
scores = []
verifications = []
batches = []
replay = False
blocked = None


class Model(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        global blocked
        envelope = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        packet = json.loads(envelope["messages"][1]["content"])
        if "parts" in packet:
            batch=[p["id"] for p in packet["parts"]]
            batches.append(batch)
            if replay and len(batches)==2:
                blocked=batch[0]
            parts = []
            for p in packet["parts"]:
                fail = p["file"] == "inc.h" and p["from"] == 1 and calls.count(p["id"]) < 3
                if replay: fail=p["id"]==blocked and calls.count(blocked)<3
                calls.append(p["id"])
                row = {"id":p["id"]}
                row["evidence"] = []
                if fail:
                    row["evidence"] = [dict(kind="issue",line=9999,detail="invalid")]
                if not replay and p["file"] == "main.c":
                    row["evidence"] = [dict(kind="question", line=1, quote="shared",
                                            detail="确认 shared 的定义", symbol="shared")]
                parts.append(row)
            result = {"parts": parts}
        elif "questions" in packet:
            verifications.append(packet)
            result = {"items":[dict(id=q["id"],status="confirmed",reason="测试错误引用",ref=9999) for q in packet["questions"]]}
        else:
            scores.append(packet)
            result = dict(total_score=75, summary="本机测试", issues=[], scores={k: 15 for k in
                          ("correctness", "memory_safety", "concurrency", "os_knowledge", "code_quality")})
            result["reasons"]={k:"局部实现完成，边界覆盖有限（测试数据）。" for k in result["scores"]}
        body = json.dumps({"choices": [{"finish_reason": "stop", "message": {"content": "broken JSON" if ("source_files" in packet and len(scores)==1) or (replay and "parts" in packet and len(batches)==2) else json.dumps(result)}}]}).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def main():
    global replay
    parser=argparse.ArgumentParser()
    parser.add_argument("--report",type=Path,help="Replay an existing 205-file checkpoint using a temporary copy and local model")
    report_path=parser.parse_args().report
    replay=report_path is not None
    model = ThreadingHTTPServer(("127.0.0.1", 0), Model)
    threading.Thread(target=model.serve_forever, daemon=True).start()
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        binary = "os-kernel-review-agent" + (".exe" if os.name == "nt" else "")
        shutil.copy(ROOT / "target/debug" / binary, root)
        shutil.copytree(ROOT / "frontend", root / "frontend", ignore=shutil.ignore_patterns("assets", "node_modules"))
        shutil.copytree(ROOT / "backend/include", root / "backend/include")
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        env = dict(os.environ, HOST="127.0.0.1", PORT=str(port), DEEPSEEK_API_KEY="local-fixture",
                   DEEPSEEK_BASE_URL=f"http://127.0.0.1:{model.server_port}")
        def start():
            return subprocess.Popen([str(root / binary)], cwd=root, env=env, stdout=subprocess.DEVNULL)
        def request(path, data=None, headers=None):
            with urlopen(Request(f"http://127.0.0.1:{port}"+path, data=data, headers=headers or {}), timeout=10) as r:
                return json.load(r)
        def ready():
            for _ in range(100):
                try:
                    request("/api/health")
                    return
                except OSError:
                    time.sleep(.1)
            raise RuntimeError("server startup failed")
        def report(task):
            for _ in range(500):
                t = request("/api/tasks/"+task)
                if t["status"] != "running":
                    return request(t["report_url"])
                time.sleep(.1)
            raise RuntimeError("task timeout")
        process = start()
        try:
            ready()
            if replay:
                initial=json.loads(report_path.read_bytes())
                task=initial["task_id"]
                files=initial["inspection"]["files"]
                source=report_path.resolve().parent.parent/"uploads"/task/"project"
                target=root/"uploads"/task/"project"
                saved=set()
                failed=set()
                fresh=set()
                for fi,f in enumerate(files):
                    name=f["file"]
                    (target/name).parent.mkdir(parents=True,exist_ok=True)
                    shutil.copyfile(source/name,target/name)
                    for pi,part in enumerate(f["parts"]):
                        key=f"{fi}-{pi}"
                        (saved if part["result"] is not None else failed if part["error"] else fresh).add(key)
                assert (len(files),len(saved),len(failed),len(fresh))==(205,39,19,173)
                (root/"reports").mkdir(exist_ok=True)
                shutil.copyfile(report_path,root/"reports"/(task+".json"))
                endpoint="/api/tasks/"+task+"/retry"
                headers={"Content-Type":"application/json"}
                request(endpoint,b"{}",headers)
                partial=report(task)
                assert partial["review"]["total_score"]==75 and partial["inspection"]["phase"]=="partial_score" and not saved.intersection(calls)
                assert set(calls[:len(fresh)])==fresh and failed.issubset(calls[len(fresh):])
                assert calls.count(blocked)==3 and partial["coverage"]["ai_selected_files"]==204
                other=[p for f in partial["inspection"]["files"] for p in f["parts"] if p["result"] is None]
                assert len(other)==1 and other[0]["error"]
                process.terminate()
                process.wait()
                process=start()
                ready()
                before=len(calls)
                request(endpoint,b"{}",headers)
                final=report(task)
                assert calls[before:]==[blocked] and len(scores)==3 and final["review"]["total_score"]==75
                assert final["coverage"]["ai_selected_files"]==205 and final["inspection"]["phase"]=="complete"
                print("PASS 205-file replay: 39 saved, 173 new first, 19 previous failures recovered; bad middle batch continued; 204/205 clearly labeled partial score; restart resent one piece; invalid final JSON retried only scoring")
                return
            archive = io.BytesIO()
            with zipfile.ZipFile(archive, "w") as z:
                z.writestr("inc.h", "/* shared */\n" * 1200)
                z.writestr("main.c", "int shared;\n")
                z.writestr("boot.S", "nop\n")
                z.writestr("notes.pdf", b"document")
            data = (b'--hybrid\r\nContent-Disposition: form-data; name="file"; filename="mix.zip"\r\n\r\n'
                    + archive.getvalue() + b"\r\n--hybrid--\r\n")
            task = request("/api/tasks", data, {"Content-Type": "multipart/form-data; boundary=hybrid"})["task_id"]
            partial = report(task)
            assert partial["review"]["total_score"]==75 and partial["inspection"]["phase"]=="partial_score"
            assert partial["coverage"]["ai_total_files"] == 3 and partial["coverage"]["ai_selected_files"] == 2
            # Persisted successful pieces survive a service restart.
            process.terminate()
            process.wait()
            process = start()
            ready()
            before = list(calls)
            request("/api/tasks/"+task+"/retry", b'{"file":"inc.h"}', {"Content-Type":"application/json"})
            final = report(task)
            assert final["coverage"]["static_total"] == 1
            assert final["coverage"]["ai_selected_files"] == 3 and len(verifications) == 1 and len(scores) == 3
            assert final["review"]["total_score"] == 75 and "实际构建未验证" in final["message"]
            assert all(p["result"] is not None for f in final["inspection"]["files"] for p in f["parts"])
            assert all(c in before for c in calls[len(before):]) and len(calls[len(before):]) == 1
            assert "numbered_lines" not in json.dumps(scores[0]) and not scores[0]["confirmed"]
            print("PASS mixed ZIP, assembly/header denominator, invalid range, persisted retry, cross-file verification and score gate")
        finally:
            process.terminate()
            process.wait()
            model.shutdown()
            model.server_close()


if __name__ == "__main__":
    main()

