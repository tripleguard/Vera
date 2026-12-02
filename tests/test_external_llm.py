"""Regression coverage for the external OpenAI-compatible chat request."""

import json
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from main.llm_server import LlamaClient


_MESSAGES = [{"role": "user", "content": "Привет"}]
_RESPONSE = {"choices": [{"message": {"content": "ok"}}]}
_STREAM_CHUNK = {"choices": [{"delta": {"content": "ok"}}]}


class _ChatHandler(BaseHTTPRequestHandler):
    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.requests.append((self.path, payload))
        if self.path != "/v1/chat/completions":
            self.send_error(404)
            return
        expected = self.server.expected_model
        if expected is not None and payload.get("model") != expected:
            self.send_response(400)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(b'{"error":{"message":"model is required","type":"invalid_request_error"}}')
            return

        self.send_response(200)
        if payload.get("stream"):
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            self.wfile.write(f"data: {json.dumps(_STREAM_CHUNK)}\n\ndata: [DONE]\n\n".encode())
        else:
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(json.dumps(_RESPONSE).encode())

    def log_message(self, *_):
        pass


class ExternalLLMTests(unittest.TestCase):
    def setUp(self):
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), _ChatHandler)
        self.server.expected_model = "qwen3.5:9b"
        self.server.requests = []
        self.thread = threading.Thread(target=self.server.serve_forever, kwargs={"poll_interval": 0.02})
        self.thread.start()
        self.base_url = f"http://127.0.0.1:{self.server.server_port}"

    def tearDown(self):
        self.server.shutdown()
        self.thread.join()
        self.server.server_close()

    def test_external_chat_transmits_exact_configured_identifier(self):
        client = LlamaClient(base_url=self.base_url, model_id=" qwen3.5:9b ")
        self.addCleanup(client._session.close)

        self.assertEqual(client.create_chat_completion(_MESSAGES), _RESPONSE)
        self.assertEqual(self.server.requests, [
            ("/v1/chat/completions", {"messages": _MESSAGES, "model": "qwen3.5:9b"}),
        ])

    def test_external_stream_with_lm_studio_style_identifier(self):
        self.server.expected_model = "qwen/qwen3.5-2b"
        client = LlamaClient(base_url=f"{self.base_url}/v1/", model_id="qwen/qwen3.5-2b")
        self.addCleanup(client._session.close)

        self.assertEqual(list(client.create_chat_completion(_MESSAGES, stream=True)), [_STREAM_CHUNK])
        self.assertEqual(self.server.requests, [
            ("/v1/chat/completions", {
                "messages": _MESSAGES, "model": "qwen/qwen3.5-2b", "stream": True,
            }),
        ])

    def test_external_without_model_reproduces_ollama_http_400(self):
        client = LlamaClient(base_url=self.base_url)
        self.addCleanup(client._session.close)

        with self.assertRaisesRegex(RuntimeError, r"400 Client Error.*model is required"):
            client.create_chat_completion(_MESSAGES)
        self.assertNotIn("model", self.server.requests[0][1])

    def test_embedded_chat_does_not_send_an_external_identifier(self):
        self.server.expected_model = None
        client = LlamaClient(port=self.server.server_port)
        self.addCleanup(client._session.close)

        self.assertEqual(client.create_chat_completion(_MESSAGES), _RESPONSE)
        self.assertEqual(self.server.requests, [
            ("/v1/chat/completions", {"messages": _MESSAGES}),
        ])


if __name__ == "__main__":
    unittest.main()
