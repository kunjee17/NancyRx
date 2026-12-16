"""Build, run and stop the configured example from a directory without sources."""
import base64
import http.client
import os
from pathlib import Path
import secrets
import selectors
import shutil
import signal
import subprocess
import tempfile
from html.parser import HTMLParser

ROOT = Path(__file__).resolve().parents[1]

class Page(HTMLParser):
    def __init__(self):
        super().__init__()
        self.links = []
        self.csrf = None
    def handle_starttag(self, tag, attributes):
        attributes = dict(attributes)
        if tag == "link":
            self.links.append(attributes.get("href"))
        if tag == "input" and attributes.get("name") == "csrf_token":
            self.csrf = attributes["value"]

def configuration():
    env = os.environ.copy()
    for name in list(env):
        if name.startswith("NANCY_"):
            del env[name]
    env.update(NANCY_SECURITY_KEY=base64.urlsafe_b64encode(secrets.token_bytes(64)).decode().rstrip("="),
               NANCY_BEARER_TOKEN=secrets.token_urlsafe(32), NANCY_BIND="127.0.0.1:0",
               NANCY_BASE="/app", NANCY_ALLOW_HTTP="1", NANCY_DRAIN_SECONDS="2")
    return env

def request(connection, path, token=None, cookie=None, csrf=None, method="GET"):
    headers = {}
    if token:
        headers["Authorization"] = "Bearer " + token
    if cookie:
        headers["Cookie"] = cookie
    if csrf:
        headers["X-CSRF-Token"] = csrf
    connection.request(method, path, headers=headers)
    response = connection.getresponse()
    result = response.status, response.read(), response.getheaders()
    connection.close()
    return result

def cookie(headers, name):
    from http.cookies import SimpleCookie
    for key, value in headers:
        if key.lower() == "set-cookie":
            parsed = SimpleCookie(value)
            if name in parsed:
                return name + "=" + parsed[name].value
    raise AssertionError("missing " + name)

def verify_application(connect, token, expected_url, secure=False):
    status, body, _ = request(connect(), "/app/")
    page = Page()
    page.feed(body.decode())
    assert status == 200 and "/app/assets/app.css" in page.links
    assert request(connect(), "/app/assets/app.css")[1] == b"body { font-family: sans-serif; }"
    assert request(connect(), "/app/api")[0] == 401
    status, body, _ = request(connect(), "/app/api", token)
    assert status == 200 and expected_url.encode() in body
    status, body, headers = request(connect(), "/app/api/form", token)
    assert status == 200
    if secure:
        assert any(key.lower() == "set-cookie" and "Secure" in value and "HttpOnly" in value and "Path=/app" in value for key, value in headers)
    client = cookie(headers, "_nrx_csrf")
    form = Page()
    form.feed(body.decode())
    assert form.csrf
    status, _, headers = request(connect(), "/app/api/preferences", token, client, form.csrf, "POST")
    assert status == 200
    if secure:
        assert any(key.lower() == "set-cookie" and "Secure" in value and "HttpOnly" in value and "Path=/app" in value for key, value in headers)
    session = cookie(headers, "_nrx_session")
    assert request(connect(), "/app/api/preferences", token, session)[1] == b"dark"
    assert request(connect(), "/app/api/preferences", token)[1] == b"default"
    status, body, _ = request(connect(), "/app/%FF")
    assert status == 400 and b"src/" not in body and b"panicked" not in body
    return session

def main():
    os.environ.setdefault("CARGO_BUILD_JOBS", "1")
    subprocess.run(["cargo", "build", "--locked", "--all-features", "--example", "hosted_app", "--target-dir", str(ROOT / "target")], cwd=ROOT, check=True)
    with tempfile.TemporaryDirectory(prefix="nancyrx-host-smoke-") as directory:
        binary = Path(directory) / "nancyrx-host"
        shutil.copy2(ROOT / "target/debug/examples/hosted_app", binary)
        env = configuration()
        missing = env.copy()
        del missing["NANCY_SECURITY_KEY"]
        result = subprocess.run([str(binary)], cwd=directory, env=missing, capture_output=True, text=True, timeout=10)
        assert result.returncode != 0 and "NANCY_SECURITY_KEY" in result.stderr and "LISTENING" not in result.stdout
        process = subprocess.Popen([str(binary)], cwd=directory, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        try:
            with selectors.DefaultSelector() as selector:
                selector.register(process.stdout, selectors.EVENT_READ)
                assert selector.select(30), "host startup timed out"
                line = process.stdout.readline().strip()
            assert line.startswith("LISTENING "), line
            host, port = line.removeprefix("LISTENING ").rsplit(":", 1)
            verify_application(lambda: http.client.HTTPConnection(host, int(port), timeout=5), env["NANCY_BEARER_TOKEN"], "/app/api")
            process.send_signal(signal.SIGTERM)
            output, errors = process.communicate(timeout=10)
            assert process.returncode == 0, errors
            assert env["NANCY_SECURITY_KEY"] not in output + errors and env["NANCY_BEARER_TOKEN"] not in output + errors
            print("Source-free host, embedded assets/views, authentication, CSRF, sessions, startup errors and SIGTERM shutdown passed")
        finally:
            if process.poll() is None:
                process.kill()
                process.communicate()

if __name__ == "__main__":
    main()
