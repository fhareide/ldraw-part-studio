"""Drive LDraw Part Studio through its MCP server, as an AI agent would, and
check the window's state after each step.

    python tests/e2e/run.py [scenario.json ...]   (default: every scenarios/*.json)

Builds nothing: run `cargo build -p ldps-app` first (or pass --exe). Each
scenario gets a fresh window, settings of its own and a scratch copy of
tests/e2e/parts, and the window is closed after it. A scenario is a list of
steps: {"tool": name, "args": {...}, "expect": {"a.b": value, ...}}; each key
of "expect" is a path into the tool's answer (`selection.vertices`,
`selected_lines` for the list of selected line numbers). Pictures are saved
next to the scenario's output for a person to look at.
"""
import argparse, base64, glob, json, os, shutil, subprocess, sys, tempfile, time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))


class Server:
    def __init__(self, exe, live):
        env = dict(os.environ, LDPS_LIVE_FILE=live)
        self.p = subprocess.Popen([exe, "--mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env)
        self.n = 0
        self.call("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "e2e", "version": "1"}})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, msg):
        self.p.stdin.write((json.dumps(msg) + "\n").encode())
        self.p.stdin.flush()

    def call(self, method, params):
        self.n += 1
        self.send({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params})
        while True:
            line = self.p.stdout.readline()
            if not line:
                raise RuntimeError("the MCP server closed")
            m = json.loads(line)
            if m.get("id") == self.n:
                return m

    def close(self):
        self.p.stdin.close()
        self.p.wait(timeout=10)


def get(d, path):
    """A value by its path; `selected_lines` is the selected line numbers."""
    if path == "selected_lines":
        return [x["line"] for x in d["selection"]["selected_lines"]]
    for k in path.split("."):
        d = d[int(k)] if isinstance(d, list) else d[k]
    return d


def run(exe, scenario, out):
    work = tempfile.mkdtemp(prefix="ldps-e2e-")
    shutil.copytree(os.path.join(HERE, "parts"), os.path.join(work, "parts"))
    os.makedirs(os.path.join(work, "appdata"))
    live = os.path.join(work, "live.json")
    steps = json.load(open(scenario))
    env = dict(os.environ, APPDATA=os.path.join(work, "appdata"), LDPS_LIVE_FILE=live)
    part = os.path.join(work, "parts", "test.dat")
    app = subprocess.Popen([exe, "--allow-agents", part], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    failures = 0
    try:
        for _ in range(60):
            if os.path.exists(live):
                break
            time.sleep(0.5)
        time.sleep(2)
        s = Server(exe, live)
        for k, step in enumerate(steps):
            if "tool" not in step:
                continue
            r = s.call("tools/call", {"name": step["tool"], "arguments": step.get("args", {})})
            res = r.get("result", {})
            label = f"{k:02d} {step['tool']} {json.dumps(step.get('args', {}))}"
            if res.get("isError") or "error" in r:
                text = res.get("content", [{}])[0].get("text") if res else r["error"]
                if step.get("error"):
                    print(f"  ok    {label}: refused as expected")
                else:
                    failures += 1
                    print(f"  FAIL  {label}: {text}")
                continue
            for c in res.get("content", []):
                if c["type"] == "image":
                    path = os.path.join(out, f"{os.path.basename(scenario)[:-5]}-{k:02d}.png")
                    open(path, "wb").write(base64.b64decode(c["data"]))
            got = res.get("structuredContent", {})
            bad = []
            for path, want in step.get("expect", {}).items():
                try:
                    have = get(got, path)
                except (KeyError, IndexError, TypeError):
                    have = "<missing>"
                if have != want:
                    bad.append(f"{path} is {json.dumps(have)}, expected {json.dumps(want)}")
            if bad:
                failures += 1
                print(f"  FAIL  {label}\n        " + "\n        ".join(bad))
            else:
                print(f"  ok    {label}")
        s.close()
    finally:
        app.terminate()
        app.wait(timeout=10)
        shutil.rmtree(work, ignore_errors=True)
    return failures


def main():
    a = argparse.ArgumentParser()
    a.add_argument("scenarios", nargs="*")
    a.add_argument("--exe", default=os.path.join(ROOT, "target", "debug", "ldps-app.exe" if os.name == "nt" else "ldps-app"))
    a.add_argument("--out", default=os.path.join(tempfile.gettempdir(), "ldps-e2e"))
    args = a.parse_args()
    args.exe = os.path.abspath(args.exe)
    os.makedirs(args.out, exist_ok=True)
    scenarios = args.scenarios or sorted(glob.glob(os.path.join(HERE, "scenarios", "*.json")))
    total = 0
    for sc in scenarios:
        print(os.path.basename(sc))
        total += run(args.exe, sc, args.out)
    print(f"{total} failed" if total else "all passed", f"(pictures in {args.out})")
    sys.exit(1 if total else 0)


if __name__ == "__main__":
    main()
