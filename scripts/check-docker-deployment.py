"""Exercise the real Docker image behind a TLS-terminating Nginx proxy."""
import http.client
import os
from pathlib import Path
import secrets
import socket
import ssl
import subprocess
import tempfile
import time
import importlib.util
SPEC = importlib.util.spec_from_file_location("host_smoke", Path(__file__).with_name("check-host-deployment.py"))
host_smoke = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(host_smoke)

ROOT = Path(__file__).resolve().parents[1]

def run(arguments, env, capture=False, check=True):
    return subprocess.run(arguments, cwd=ROOT, env=env, check=check, text=True,
                          stdout=subprocess.PIPE if capture else None,
                          stderr=subprocess.PIPE if capture else None)

def main():
    (ROOT / "target").mkdir(exist_ok=True)
    env = host_smoke.configuration()
    del env["NANCY_ALLOW_HTTP"]
    project = "nancyrx-m9-" + secrets.token_hex(4)
    with socket.socket() as reserved:
        reserved.bind(("127.0.0.1", 0))
        port = reserved.getsockname()[1]
    octet = 20 + secrets.randbelow(180)
    env.update(NANCY_HTTPS_PORT=str(port), NANCY_PUBLIC_AUTHORITY=f"localhost:{port}",
               NANCY_PROXY_IP=f"172.30.{octet}.2", NANCY_APP_IP=f"172.30.{octet}.3",
               NANCY_SUBNET=f"172.30.{octet}.0/24", BUILD_JOBS=os.environ.get("NANCY_CHECK_JOBS", "1"))
    compose = ["docker", "compose", "-p", project, "-f", str(ROOT / "deploy/compose.yaml")]
    with tempfile.TemporaryDirectory(prefix="docker-tls-", dir=ROOT / "target") as directory:
        certificate = Path(directory) / "cert.pem"
        private_key = Path(directory) / "key.pem"
        run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-sha256", "-noenc", "-days", "1",
             "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1",
             "-keyout", str(private_key), "-out", str(certificate)], env, capture=True)
        env.update(NANCY_CERTIFICATE_FILE=str(certificate), NANCY_PRIVATE_KEY_FILE=str(private_key))
        context = ssl.create_default_context(cafile=str(certificate))
        connect = lambda: http.client.HTTPSConnection("localhost", port, context=context, timeout=5)
        try:
            run(compose + ["config", "--quiet"], env)
            run(compose + ["up", "-d", "--build"], env)
            deadline = time.monotonic() + 60
            while True:
                try:
                    if host_smoke.request(connect(), "/app/health")[0] == 200:
                        break
                except (OSError, http.client.HTTPException):
                    pass
                if time.monotonic() >= deadline:
                    raise AssertionError("proxy/app readiness deadline exceeded")
                time.sleep(0.1)  # condition-based readiness retry, not test ordering
            token = env["NANCY_BEARER_TOKEN"]
            session = host_smoke.verify_application(connect, token, f"https://localhost:{port}/app/api", secure=True)
            connection = connect()
            connection.request("GET", "/app/api", headers={"Authorization": "Bearer " + token,
                "Forwarded": "for=203.0.113.1;proto=http;host=evil.test",
                "X-Forwarded-Host": "evil.test", "X-Forwarded-Proto": "http"})
            response = connection.getresponse()
            assert response.status == 200 and f"https://localhost:{port}/app/api".encode() in response.read()
            connection.close()
            # Exercise an actual protocol upgrade through the TLS proxy.
            websocket = context.wrap_socket(socket.create_connection(("localhost", port), timeout=5), server_hostname="localhost")
            websocket.sendall((f"GET /app/api/ws HTTP/1.1\r\nHost: localhost:{port}\r\n"
                f"Authorization: Bearer {token}\r\nOrigin: https://localhost:{port}\r\n"
                "Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n"
                "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n").encode())
            handshake = b""
            while not handshake.endswith(b"\r\n\r\n"):
                byte = websocket.recv(1)
                assert byte and len(handshake) < 16384, "incomplete WebSocket handshake"
                handshake += byte
            assert handshake.startswith(b"HTTP/1.1 101") and b"s3pPLMBiTxaQ9kYGzzhZRbK+xOo=" in handshake
            # A masked client text frame; the server must echo the unmasked text.
            websocket.sendall(b"\x81\x85" + b"abcd" + bytes(value ^ b"abcd"[index % 4] for index, value in enumerate(b"hello")))
            echo = b""
            while len(echo) < 7:
                chunk = websocket.recv(7 - len(echo))
                assert chunk, "WebSocket disconnected before echo"
                echo += chunk
            assert echo == b"\x81\x05hello"
            container = run(compose + ["ps", "-q", "nancy"], env, capture=True).stdout.strip()
            assert run(["docker", "inspect", "--format", "{{.Config.User}}", container], env, capture=True).stdout.strip() == "10001:10001"
            for path in ["/app/Cargo.toml", "/app/src", "/build"]:
                run(["docker", "exec", container, "test", "!", "-e", path], env)
            run(compose + ["stop", "nancy"], env)
            assert run(["docker", "inspect", "--format", "{{.State.ExitCode}}", container], env, capture=True).stdout.strip() == "0"
            data = websocket.recv(64)
            assert data.startswith(b"\x88"), "expected a WebSocket close frame during shutdown"
            websocket.close()
            run(compose + ["start", "nancy"], env)
            deadline = time.monotonic() + 30
            while True:
                try:
                    status, data, _ = host_smoke.request(connect(), "/app/api/preferences", token, session)
                    if status == 200:
                        assert data == b"dark"
                        break
                except (OSError, http.client.HTTPException):
                    pass
                if time.monotonic() >= deadline:
                    raise AssertionError("restarted host readiness deadline exceeded")
                time.sleep(0.1)
            print("Docker TLS proxy, canonical forwarded context, subpaths, assets/views, sessions, WebSocket upgrade/echo/close, nonroot/source-free image and graceful restart passed")
        finally:
            run(compose + ["down", "--volumes", "--remove-orphans", "--rmi", "local"], env, check=False)

if __name__ == "__main__":
    main()
