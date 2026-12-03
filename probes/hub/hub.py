#!/usr/bin/env python3
"""Stub hub for the hub-probe mod: logs every request as a JSON line, and holds
or answers the requests the probes need held.

  hub.py serve [--port 47800] [--socket PATH] [--log FILE]
  hub.py ctl key=value ...        change settings (values are JSON, else strings)
  hub.py ctl release              answer every held /poll with {"cmd": "noop"}
  hub.py ctl show                 print the settings

Endpoints the mod uses:
  POST /event          a log line from the mod; answered at once
  GET  /config         the probes the mod should run (settings "probes")
  POST /poll           held until released or until the client goes away
  POST /check          a tool.check question; held check_hold seconds when the
                       tool is in check_tools, then answered check_answer
  POST /ask-question   an AskUserQuestion call; answered with ask_mode/answers
Every held request also logs a "held-end" line saying how long it was held and
why it ended (client-closed, released, answered).
"""

import json
import os
import select
import socket
import socketserver
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.request import Request, urlopen

HERE = os.path.dirname(os.path.abspath(__file__))
DEFAULT_PORT = 47800
DEFAULT_SOCKET = os.path.join(os.environ.get("XDG_RUNTIME_DIR", "/tmp"), "hub-probe", "hub.sock")

settings = {
    # Long-poll variants the mod runs from session.start: tcp, unix, tcp-signal,
    # tcp-timeout. Empty: none.
    "probes": [],
    "check_tools": ["Bash"],
    "check_hold": 0,
    # allow, deny, ask, or pass (the mod hands the engine's own verdict up).
    "check_answer": "pass",
    # When set, a held /check is answered {"decision": "wait"} after this many
    # seconds, and the mod asks again until check_hold has passed in all.
    "check_chunk": 0,
    # pass (the dialog runs), result (the hook answers in place of the tool),
    # prefill (the hook fills the input's answers and calls next), race (the
    # dialog runs while /ask-wait is held; whichever answers first wins).
    "ask_mode": "pass",
    "ask_answer": None,
    # In ask_mode "race", how long /ask-wait holds before the hub answers.
    "ask_hold": 15,
    "socket": DEFAULT_SOCKET,
}
lock = threading.Lock()
release_gen = 0
check_started = {}
log_file = None


def log(entry):
    entry = {"t": round(time.time(), 3), "hms": time.strftime("%H:%M:%S"), **entry}
    line = json.dumps(entry, ensure_ascii=False)
    with lock:
        log_file.write(line + "\n")
        log_file.flush()
    print(line[:300], flush=True)


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    transport = "tcp"

    def log_message(self, *args):
        pass

    def read_body(self):
        n = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(n) if n else b""
        try:
            return json.loads(raw) if raw else None
        except ValueError:
            return raw.decode("utf-8", "replace")

    def reply(self, obj, status=200):
        data = json.dumps(obj).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def client_gone(self):
        r, _, _ = select.select([self.connection], [], [], 0)
        if not r:
            return False
        try:
            return self.connection.recv(1, socket.MSG_PEEK) == b""
        except OSError:
            return True

    def hold(self, seconds, released=None):
        """Wait up to `seconds` (None: forever). Returns why the wait ended."""
        start = time.time()
        while True:
            if self.client_gone():
                return "client-closed", time.time() - start
            if released is not None and released():
                return "released", time.time() - start
            if seconds is not None and time.time() - start >= seconds:
                return "answered", time.time() - start
            time.sleep(0.2)

    def do_GET(self):
        self.handle_any(None)

    def do_POST(self):
        self.handle_any(self.read_body())

    def handle_any(self, body):
        path = self.path.split("?")[0]
        base = {"transport": self.transport, "method": self.command, "path": self.path}
        if path == "/control":
            self.control(body)
            return
        log({**base, "body": body})
        if path == "/config":
            with lock:
                self.reply({k: settings[k] for k in ("probes", "socket")})
        elif path == "/poll" and "trickle=1" in self.path:
            self.trickle(base, body)
        elif path == "/poll":
            gen = release_gen
            why, held = self.hold(None, lambda: release_gen != gen)
            log({**base, "kind": "held-end", "why": why, "held_s": round(held, 3), "req": body})
            if why == "released":
                self.reply({"cmd": "noop"})
        elif path == "/check":
            with lock:
                tools, hold_s, answer = settings["check_tools"], settings["check_hold"], settings["check_answer"]
                chunk = settings["check_chunk"]
                tool = body.get("tool") if isinstance(body, dict) else None
                first = check_started.setdefault(body.get("tool_use_id"), time.time())
            left = hold_s - (time.time() - first)
            if tool in tools and chunk and left > chunk:
                why, held = self.hold(chunk)
                log({**base, "kind": "held-end", "why": why, "held_s": round(held, 3), "req": body})
                if why == "answered":
                    self.reply({"decision": "wait"})
                return
            if tool in tools and left > 0:
                why, held = self.hold(left)
                log({**base, "kind": "held-end", "why": why, "held_s": round(held, 3), "req": body})
                if why != "answered":
                    return
            self.reply({"decision": answer if tool in tools else "pass"})
        elif path == "/ask-wait":
            with lock:
                hold_s, answers = settings["ask_hold"], settings["ask_answer"]
            if answers is None:
                answers = {q["question"]: q["options"][-1]["label"] for q in body.get("questions") or []}
            why, held = self.hold(hold_s)
            log({**base, "kind": "held-end", "why": why, "held_s": round(held, 3), "req": body})
            if why == "answered":
                self.reply({"answers": answers})
        elif path == "/ask-question":
            with lock:
                mode, answers = settings["ask_mode"], settings["ask_answer"]
            if answers is None and isinstance(body, dict):
                # The last option of each question, so a hub answer is told apart from a default.
                answers = {q["question"]: q["options"][-1]["label"] for q in body.get("questions") or []}
            self.reply({"mode": mode, "answers": answers})
        else:
            self.reply({"ok": True})

    def trickle(self, base, body):
        """Answers at once but sends the body a chunk every 5 s for 90 s."""
        start = time.time()
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Transfer-Encoding", "chunked")
        self.end_headers()
        why = "answered"
        try:
            while time.time() - start < 90:
                data = f"{round(time.time() - start)}\n".encode()
                self.wfile.write(b"%x\r\n%s\r\n" % (len(data), data))
                self.wfile.flush()
                time.sleep(5)
            self.wfile.write(b"0\r\n\r\n")
        except OSError:
            why = "client-closed"
        log({**base, "kind": "held-end", "why": why, "held_s": round(time.time() - start, 3), "req": body})

    def control(self, body):
        global release_gen
        with lock:
            if body.get("release"):
                release_gen += 1
            settings.update(body.get("set") or {})
            snapshot = dict(settings)
        log({"transport": self.transport, "path": "/control", "body": body})
        self.reply(snapshot)


class UnixHandler(Handler):
    transport = "unix"

    # BaseHTTPRequestHandler wants a (host, port) client address.
    def address_string(self):
        return "unix"


class ThreadingTCP(socketserver.ThreadingMixIn, HTTPServer):
    daemon_threads = True
    allow_reuse_address = True


class ThreadingUnix(socketserver.ThreadingMixIn, socketserver.UnixStreamServer):
    daemon_threads = True

    def get_request(self):
        conn, _ = super().get_request()
        return conn, ("unix", 0)


def serve(argv):
    global log_file
    port, sock_path, log_path = DEFAULT_PORT, DEFAULT_SOCKET, None
    i = 0
    while i < len(argv):
        if argv[i] == "--port":
            port = int(argv[i + 1])
        elif argv[i] == "--socket":
            sock_path = argv[i + 1]
        elif argv[i] == "--log":
            log_path = argv[i + 1]
        i += 2
    if log_path is None:
        os.makedirs(os.path.join(HERE, "logs"), exist_ok=True)
        log_path = os.path.join(HERE, "logs", time.strftime("hub-%Y%m%d-%H%M%S.jsonl"))
    log_file = open(log_path, "a", encoding="utf-8")
    settings["socket"] = sock_path
    os.makedirs(os.path.dirname(sock_path), mode=0o700, exist_ok=True)
    if os.path.exists(sock_path):
        os.unlink(sock_path)
    tcp = ThreadingTCP(("127.0.0.1", port), Handler)
    unix = ThreadingUnix(sock_path, UnixHandler)
    threading.Thread(target=unix.serve_forever, daemon=True).start()
    log({"kind": "hub-start", "port": port, "socket": sock_path, "log": log_path, "pid": os.getpid()})
    try:
        tcp.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        log({"kind": "hub-stop"})
        os.unlink(sock_path)


def ctl(argv):
    port = int(os.environ.get("HUB_PROBE_PORT", DEFAULT_PORT))
    body = {"set": {}}
    for arg in argv:
        if arg == "release":
            body["release"] = True
        elif arg == "show":
            pass
        else:
            key, _, value = arg.partition("=")
            try:
                body["set"][key] = json.loads(value)
            except ValueError:
                body["set"][key] = value
    req = Request(f"http://127.0.0.1:{port}/control", json.dumps(body).encode(),
                  {"Content-Type": "application/json"})
    print(urlopen(req, timeout=5).read().decode())


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "ctl":
        ctl(sys.argv[2:])
    elif len(sys.argv) > 1 and sys.argv[1] == "serve":
        serve(sys.argv[2:])
    else:
        print(__doc__)
