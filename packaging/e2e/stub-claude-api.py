#!/usr/bin/env python3
"""A stand-in for the Claude API, so a check can run the real Claude Code with no account.

    packaging/e2e/stub-claude-api.py [port]

stub-claude-api.ps1 for systems with Python. Every conversation gets the same answer. Requests that
carry tools (Claude Code's own turns, not its small side requests) wait THINK seconds first, so the
turn is there to be seen. It only listens on localhost.
"""
import http.server
import json
import sys
import time
import uuid

THINK = 10
REPLY = "The stub says 40217."


class Stub(http.server.BaseHTTPRequestHandler):
    def answer(self, status, kind, body):
        body = body.encode()
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)

    def do_GET(self):
        self.answer(404, "application/json", '{"type":"error","error":{"type":"not_found_error","message":"not in the stub"}}')

    do_HEAD = do_GET

    def do_POST(self):
        request = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        path = self.path.split("?")[0]
        if path == "/v1/messages/count_tokens":
            return self.answer(200, "application/json", '{"input_tokens":10}')
        if path != "/v1/messages":
            return self.do_GET()
        asked = json.loads(request)
        if asked.get("tools"):
            time.sleep(THINK)
        message = {
            "id": f"msg_{uuid.uuid4().hex}", "type": "message", "role": "assistant", "model": asked.get("model", "claude"),
            "content": [{"type": "text", "text": REPLY}], "stop_reason": "end_turn", "stop_sequence": None,
            "usage": {"input_tokens": 10, "output_tokens": 10},
        }
        if not asked.get("stream"):
            return self.answer(200, "application/json", json.dumps(message))
        events = [
            {"type": "message_start", "message": {**message, "content": [], "stop_reason": None}},
            {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}},
            {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": REPLY}},
            {"type": "content_block_stop", "index": 0},
            {"type": "message_delta", "delta": {"stop_reason": "end_turn", "stop_sequence": None}, "usage": {"output_tokens": 10}},
            {"type": "message_stop"},
        ]
        self.answer(200, "text/event-stream", "".join(f"event: {e['type']}\ndata: {json.dumps(e)}\n\n" for e in events))


http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1]) if len(sys.argv) > 1 else 8765), Stub).serve_forever()
