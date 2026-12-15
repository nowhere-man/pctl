"""Run a real Mihomo with disposable settings and synthetic loopback nodes.
The OS integration commands are replaced so a test cannot change desktop settings.
"""
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
import json
import os
import socket
import subprocess
import sys
import tempfile
import threading
import time

PCTL = Path(sys.argv[1]).resolve()
CORE = Path(sys.argv[2]).resolve()
PROFILE = """allow-lan: true
tun: {enable: true}
proxies:
  - {name: '日本 01', type: http, server: 127.0.0.1, port: 1}
  - {name: 'JP 02', type: http, server: 127.0.0.1, port: 2}
proxy-groups:
  - {name: 测试, type: select, proxies: [自动, '日本 01', 'JP 02']}
  - {name: 自动, type: url-test, proxies: ['日本 01', 'JP 02']}
  - {name: Web, type: select, proxies: [测试, DIRECT]}
rules:
  - DOMAIN,example.org,Web
  - GEOIP,CN,DIRECT
  - MATCH,测试
"""


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(PROFILE.encode())


with tempfile.TemporaryDirectory(dir="/tmp") as tmp:
    root = Path(tmp)
    bin_dir = root / ".local/bin"
    bin_dir.mkdir(parents=True)
    (bin_dir / "mihomo").symlink_to(CORE)
    env = dict(os.environ, HOME=tmp, XDG_RUNTIME_DIR=tmp+"/run",
               PATH=str(bin_dir)+":/usr/bin:/bin", http_proxy="http://127.0.0.1:1")
    config = root / ".config/pctl"
    for name in ("launchctl", "systemctl"):
        fake = bin_dir / name
        fake.write_text('#!/bin/sh\ntest -e "$HOME/running" || exit 1\necho "state = running"\n')
        fake.chmod(0o755)
    def run(*args, ok=True, stdin=None):
        r = subprocess.run([PCTL, *args], env=env, text=True,
                           input=stdin, capture_output=True, timeout=30)
        assert (r.returncode == 0) == ok, (args, r.stderr, r.stdout)
        return r.stdout

    with HTTPServer(("127.0.0.1", 0), Handler) as http:
        threading.Thread(target=http.serve_forever, daemon=True).start()
        run("sub", "add", stdin=f"http://127.0.0.1:{http.server_port}/example?x=1&y=2\n")
        assert not (config / "country.mmdb").exists()
        # Use a private socket and no network listener during the controller test.
        path = config / "mihomo.yaml"
        assert "mixed-port: 7890" in path.read_text()
        path.write_text(path.read_text().replace("mixed-port: 7890", "mixed-port: 0"))
        log = config / "mihomo.log"
        sock = root / "run/pctl/mihomo.sock"
        def settings():
            with socket.socket(socket.AF_UNIX) as stream:
                stream.settimeout(5)
                stream.connect(str(sock))
                client = HTTPConnection("localhost")
                client.sock = stream
                client.request("GET", "/configs")
                return json.load(client.getresponse())
        (root / "running").touch()
        core = subprocess.Popen([PCTL, "run-core"], env=env)
        try:
            for _ in range(100):
                if sock.exists():
                    break
                time.sleep(0.05)
            else:
                raise AssertionError(log.read_text())
            assert settings()["log-level"] == "error"
            assert settings()["ipv6"] is False
            report = run("test")
            assert "日本 01" in report and "JP 02" in report, report
            failed = run("auto", ok=False)
            assert failed.count("timeout") == 2 and "http" in failed
            assert log.exists()
            assert "level=warning" not in run("logs")
            # No saved node and every measurement failed. Restore the previous profile.
            previous = path.read_bytes()
            state = config / "config.toml"
            original = state.read_bytes()
            run("sub", "update", ok=False)
            assert state.read_bytes() == original and path.read_bytes() == previous
            assert "日本 01" in run("test")
            PROFILE = PROFILE.replace("type: http", "type: invalid-protocol")
            run("sub", "update", ok=False)
            assert path.read_bytes() == previous and "日本 01" in run("test")
            http.shutdown()
        finally:
            core.terminate()
            core.wait(timeout=10)
    print("Mihomo config, error logging, log writer, timeouts and rollback OK")
