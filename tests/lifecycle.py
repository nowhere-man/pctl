"""Deterministic CLI test. Replace platform commands and the controller in a private HOME."""
import json
import os
from pathlib import Path
import select
import socket
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer
from socketserver import UnixStreamServer
from urllib.parse import unquote, urlsplit

pctl = Path(sys.argv[1]).resolve()
selected = "slow"
writes = []
measurements = []


class Controller(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def respond(self, obj):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(obj).encode())

    def do_GET(self):
        path = unquote(urlsplit(self.path).path)
        if path == "/version":
            # The readiness probe only reads the status code.
            self.send_response(200)
            self.end_headers()
        elif path == "/proxies/Main":
            self.respond({"now": selected})
        else:
            measurements.append(path)
            delays = {"/proxies/slow/delay": 1023, "/proxies/日本 01/delay": 20,
                      "/proxies/dead/delay": 0}
            self.respond({"delay": delays[path]})

    def do_PUT(self):
        global selected
        if self.path == "/configs":
            self.send_response(204)
            self.end_headers()
            return
        assert self.path == "/proxies/Main"
        selected = json.loads(self.rfile.read(int(self.headers["Content-Length"])))["name"]
        writes.append(selected)
        self.send_response(204)
        self.end_headers()


# Platform commands send start/stop events to this test's private supervisor.
SUPERVISOR = r"""#!/bin/sh
case "$1" in
  --user) shift ;;
esac
case "$1" in
  print|is-active) test -f "$HOME/up" || exit 1; echo 'state = running' ;;
  bootstrap|start) echo start > "$HOME/events" ;;
  bootout) echo stop > "$HOME/events" ;;
  stop) echo stop > "$HOME/events"
                while test -f "$HOME/up"; do sleep 0.02; done ;;
  daemon-reload) ;;
  *) exit 1 ;;
esac
"""
NETWORK = r"""#!/bin/sh
case "$1" in
  -listnetworkserviceorder) printf '(1) Test Wi-Fi\n(Hardware Port: Wi-Fi, Device: en0)\n' ;;
  -set*state) echo "$3" > "$HOME/${1#-set}" ;;
  -set*) test "$3:$4" = 127.0.0.1:7890 ;;
  -get*) if grep -qs on "$HOME/${1#-get}state"; then
             printf 'Enabled: Yes\nServer: 127.0.0.1\nPort: 7890\n'
         else echo 'Enabled: No'; fi ;;
  *) exit 1 ;;
esac
"""
SETTINGS = r"""#!/bin/sh
file="$HOME/$2.$3"
case "$1" in
  get) if test -f "$file"; then cat "$file"; else echo "'none'"; fi ;;
  set) echo "$4" > "$file" ;;
  *) exit 1 ;;
esac
"""


def supervise(root):
    while True:
        event = (root / "events").read_text().strip()
        if event == "quit":
            return
        assert event == "start"
        sock = root / "run/pctl/mihomo.sock"
        with socket.socket() as listener, UnixStreamServer(str(sock), Controller) as server:
            listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            listener.bind(("127.0.0.1", 7890))
            listener.listen()
            thread = threading.Thread(target=server.serve_forever, args=(0.02,), daemon=True)
            thread.start()
            (root / "up").touch()
            assert (root / "events").read_text().strip() == "stop"
            if sys.platform == "darwin":
                # launchctl may return before the job releases its listener.
                time.sleep(0.25)
            server.shutdown()
        sock.unlink()
        (root / "up").unlink()


with tempfile.TemporaryDirectory(dir="/tmp") as tmp:
    root = Path(tmp)
    bin_dir = root / ".local/bin"
    bin_dir.mkdir(parents=True)
    for name, body in {
        "launchctl": SUPERVISOR, "systemctl": SUPERVISOR, "networksetup": NETWORK,
        "route": "#!/bin/sh\necho 'interface: en0'", "gsettings": SETTINGS,
        "mihomo": "#!/bin/sh\ntest \"$1\" = -t",
    }.items():
        path = bin_dir / name
        path.write_text(body)
        path.chmod(0o755)
    profile = root / ".config/pctl/subscriptions/1.yaml"
    profile.parent.mkdir(parents=True)
    profile.write_text("""proxies: [{name: slow, type: trojan}, {name: 日本 01, type: http}, {name: dead, type: vless}]
proxy-groups: [{name: Main, type: select, proxies: [slow, dead, 日本 01]}]
rules: ['MATCH,Main']
""")
    original = profile.read_text()
    state = root / ".config/pctl/config.toml"
    state.write_text('active_id=1\nnext_id=2\n[[subscriptions]]\nid=1\nurl="https://example.org"\napplied_filter=""\n')
    os.mkfifo(root / "events")
    threading.Thread(target=supervise, args=(root,), daemon=True).start()
    env = dict(os.environ, HOME=tmp, PATH=str(bin_dir)+":/usr/bin:/bin", XDG_RUNTIME_DIR=tmp+"/run")

    def run(*args):
        return subprocess.check_output([pctl, *args], env=env, text=True, timeout=15)

    def check_table(report, current):
        header, fast, slow, dead = report.splitlines()
        assert fast.endswith("日本 01") and slow.endswith("slow") and dead.endswith("dead")
        for line, kind, delay in [(fast, "http", "20 ms"), (slow, "trojan", "1023 ms"),
                                  (dead, "vless", "timeout")]:
            assert line.index(delay) == header.index("Latency")
            assert line.index(kind) == header.index("Type")
            assert line.startswith("*") == line.endswith(current)
        assert fast.index("日本") == slow.index("slow") == dead.index("dead") == header.index("Node")

    def choose(*args, cancel=False):
        before = len(writes)
        # Arrow up wraps to the last reachable node, skipping timeouts.
        keys = [(b"timeout", b"q")] if cancel else [(b"timeout", b"\x1b[A"), (b"[2/2]", b"\r")]
        master, slave = os.openpty()
        try:
            tty_env = dict(env, TERM="xterm-256color", CLICOLOR="1")
            tty_env.pop("NO_COLOR", None)
            with subprocess.Popen([pctl, *args], env=tty_env, stdin=slave, stderr=slave,
                                  stdout=subprocess.PIPE, text=True) as child:
                try:
                    menu = b""
                    for marker, key in keys:
                        while marker not in menu:
                            assert select.select([master], [], [], 5)[0], menu
                            menu += os.read(master, 4096)
                        assert len(writes) == before
                        assert "running" in run("status")
                        os.write(master, key)
                    report, _ = child.communicate(timeout=5)
                    assert child.returncode == 0 and b"\x1b[1mLatency" in menu
                    assert menu.index(b"20 ms") < menu.index(b"1023 ms") < menu.index(b"timeout")
                    return report
                finally:
                    if child.poll() is None:
                        child.kill()
        finally:
            os.close(master)
            os.close(slave)

    started = choose("start")
    assert started.endswith(run("status")) and "System proxy   on" in started
    assert "Subscription   1-example.org" in started and "Node           slow" in started
    assert writes == ["slow"] and len(measurements) == 3
    check_table(run("test"), "slow")
    check_table(run("auto"), "日本 01")
    assert writes == ["slow", "日本 01"] and len(measurements) == 9
    assert choose("start", cancel=True) == run("status")
    assert choose("restart", cancel=True) == run("status")
    assert len(writes) == 2 and len(measurements) == 15
    check_table(choose("select"), "slow")

    class Subscription(BaseHTTPRequestHandler):
        def do_GET(self):
            self.send_response(200)
            self.end_headers()
            self.wfile.write(original.encode())

    with HTTPServer(("127.0.0.1", 0), Subscription) as http:
        threading.Thread(target=http.serve_forever, daemon=True).start()
        url = f"http://127.0.0.1:{http.server_port}"
        state.write_text(state.read_text().replace("https://example.org", url))
        subprocess.run([pctl, "sub", "add"], env=env, input=url + "/second\n", text=True, check=True)
        run("sub", "update", "2")
        assert len(measurements) == 18
        choose("sub", "update")
        assert writes == ["slow", "日本 01", "slow", "slow"] and len(measurements) == 21
        stopped = run("stop")
        run("sub", "update", "1")
        assert len(measurements) == 21
        http.shutdown()
    assert stopped == run("status") and "System proxy   off" in stopped
    assert "Mihomo         stopped" in stopped
    check_table(run("auto"), "日本 01")
    assert "System proxy   on" in run("status")
    assert writes[4:] == ["日本 01"] and len(measurements) == 24
    run("stop")
    profile.write_text(original.replace("[slow, dead, 日本 01]", "[dead]"))
    previous = state.read_bytes()
    failed = subprocess.run([pctl, "start"], env=env, capture_output=True, text=True, timeout=15)
    assert failed.returncode != 0 and "no reachable node" in failed.stderr, failed
    assert state.read_bytes() == previous and (root / "up").exists()
    failed = subprocess.run([pctl, "auto"], env=env, capture_output=True, text=True, timeout=15)
    assert failed.returncode != 0 and "no reachable node" in failed.stderr, failed
    assert state.read_bytes() == previous and len(writes) == 5
    run("stop")
    (root / "events").write_text("quit\n")
    print("Isolated startup, ranking, auto, restart and stop OK")
