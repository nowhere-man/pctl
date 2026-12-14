"""Run a real Mihomo with disposable settings and synthetic loopback nodes.
The OS integration commands are replaced so a test cannot change desktop settings.
"""
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
import os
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
    def run(*args, stdin="", ok=True):
        r = subprocess.run([PCTL, *args], env=env, text=True, input=stdin,
                           capture_output=True, timeout=30)
        assert (r.returncode == 0) == ok, (args, r.stderr, r.stdout)
        return r.stdout

    with HTTPServer(("127.0.0.1", 0), Handler) as http:
        threading.Thread(target=http.serve_forever, daemon=True).start()
        run("sub", "add", stdin=f"http://127.0.0.1:{http.server_port}/example")
        assert not (config / "country.mmdb").exists()
        # Use a private socket and no network listener during the controller test.
        path = config / "mihomo.yaml"
        assert "mixed-port: 7890" in path.read_text()
        path.write_text(path.read_text().replace("mixed-port: 7890", "mixed-port: 0"))
        log = root / "core.log"
        with log.open("w") as output:
            core = subprocess.Popen([CORE, "-d", config, "-f", path], env=env,
                                    stdout=output, stderr=output)
        try:
            for _ in range(100):
                if (root / "run/pctl/mihomo.sock").exists():
                    break
                time.sleep(0.05)
            else:
                raise AssertionError(log.read_text())
            (root / "running").touch()
            report = run("test")
            assert "日本 01" in report and "JP 02" in report, report
            run("auto", ok=False)
            # A failed activation leaves the original subscription usable.
            run("sub", "update", ok=False)
            assert "日本 01" in run("test")
            http.shutdown()
        finally:
            core.terminate()
            core.wait(timeout=10)
    print("Mihomo config, control socket, timeouts and rollback OK")
