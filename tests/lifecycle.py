"""Deterministic CLI test. Replace platform commands and the controller in a private HOME."""
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler
from socketserver import UnixStreamServer
from urllib.parse import unquote, urlsplit

pctl = Path(sys.argv[1]).resolve()
selected = "slow"
writes = []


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
            self.respond({"version": "test"})
        elif path == "/proxies/Main":
            self.respond({"now": selected})
        else:
            delays = {"/proxies/slow/delay": 60, "/proxies/日本 01/delay": 20}
            self.respond({"delay": delays[path]})

    def do_PUT(self):
        global selected
        assert self.path == "/proxies/Main"
        selected = json.loads(self.rfile.read(int(self.headers["Content-Length"])))["name"]
        writes.append(selected)
        self.respond({})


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
    profile.write_text("""proxies: [{name: slow}, {name: 日本 01}]
proxy-groups: [{name: Main, type: select, proxies: [slow, 日本 01]}]
rules: ['MATCH,Main']
""")
    state = root / ".config/pctl/config.toml"
    state.write_text('active_id=1\nnext_id=2\n[[subscriptions]]\nid=1\nurl="https://example.org"\napplied_filter=""\n')
    os.mkfifo(root / "events")
    threading.Thread(target=supervise, args=(root,), daemon=True).start()
    env = dict(os.environ, HOME=tmp, PATH=str(bin_dir)+":/usr/bin:/bin", XDG_RUNTIME_DIR=tmp+"/run")

    def run(*args):
        return subprocess.check_output([pctl, *args], env=env, text=True, timeout=15)

    run("start")
    assert writes == ["日本 01"] and "日本 01" in state.read_text()
    assert "System proxy  pctl" in run("status")
    report = run("test")
    assert report.index("日本 01") < report.index("slow") and len(writes) == 1
    run("auto")
    assert writes == ["日本 01"] * 2
    run("restart")
    assert writes == ["日本 01"] * 3
    run("stop")
    assert "System proxy  off" in run("status")
    (root / "events").write_text("quit\n")
    print("Isolated start, fastest node, read-only ranking, restart and stop OK")
