import ast
import ctypes
import queue
import sys
import threading
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

import pytest

from main import audio_devices


ROOT = Path(__file__).resolve().parents[1]


def run_input_worker(ole32):
    """Run the actual worker body without loading Vera's models at import time."""
    calls = []
    statuses = []
    threads = []
    failures = []
    shutdown = threading.Event()
    restart = threading.Event()

    class ComAwareStream:
        def __init__(self, *, device, **kwargs):
            calls.append(("open", device))
            threads.append(threading.get_ident())

        def __enter__(self):
            if not ole32.CoInitializeEx.called:
                raise RuntimeError("Simulated WASAPI start failure: thread has no COM")
            calls.append(("start",))
            return self

        def __exit__(self, *_args):
            calls.append(("close",))
            assert not ole32.CoUninitialize.called

    def init_com(*_args):
        calls.append(("initialize",))
        threads.append(threading.get_ident())
        return 0

    def uninit_com():
        calls.append(("uninitialize",))
        threads.append(threading.get_ident())

    def run_voice(_rate):
        calls.append(("listen",))
        if calls.count(("listen",)) == 1:
            restart.set()
        else:
            shutdown.set()

    ole32.CoInitializeEx.side_effect = init_com
    ole32.CoUninitialize.side_effect = uninit_com

    def status(component, state, reason):
        statuses.append((component, state))
        if state == "error":
            failures.append(reason)
            shutdown.set()

    real_thread = threading.Thread
    globals_ = {
        "print": lambda *_args: None,
        "threading": SimpleNamespace(Thread=Mock()),
        "queue": queue,
        "_command_worker": Mock(),
        "_flush_stdin_buffer": Mock(),
        "_stdin_listener": Mock(),
        "set_heartbeat_speak_callback": Mock(),
        "set_heartbeat_route_callback": Mock(),
        "set_heartbeat_shutdown_event": Mock(),
        "autonomous_speak": Mock(),
        "route_heartbeat_task": Mock(),
        "start_heartbeat_scheduler": Mock(),
        "_runtime_status": Mock(),
        "_publish_runtime_status": Mock(),
        "stt_recognizer": Mock(),
        "stt_stream": Mock(),
        "_shutdown_event": shutdown,
        "_audio_input_restart_event": restart,
        "_audio_input_reconfigure_done_event": threading.Event(),
        "q": queue.Queue(),
        "cfg": {},
        "sd": SimpleNamespace(RawInputStream=ComAwareStream),
        "samplerate": 16000,
        "resolve_audio_device": Mock(return_value={
            "name": "Microphone", "host_api": "Windows WASAPI", "index": 4,
        }),
        "choose_input_samplerate": Mock(return_value=16000),
        "audio_callback": Mock(),
        "_run_voice_input_loop": run_voice,
        "_set_component_status": status,
    }
    # Bind the helper if present, allowing the same regression to run on the baseline.
    if hasattr(audio_devices, "audio_input_com_apartment"):
        globals_["audio_input_com_apartment"] = audio_devices.audio_input_com_apartment
    agent = ast.parse((ROOT / "main" / "agent.py").read_text(encoding="utf-8"))
    worker_fn = next(node for node in agent.body if getattr(node, "name", "") == "run_main_loop")
    exec(compile(ast.Module(body=[worker_fn], type_ignores=[]), "<agent worker>", "exec"), globals_)
    worker = real_thread(target=globals_["run_main_loop"], daemon=True)
    worker.start()
    worker.join(timeout=3)
    assert not worker.is_alive()
    assert not failures, failures
    return calls, statuses, threads, worker.ident


def test_wasapi_stream_restart_shares_worker_com_and_uninitializes_after_close():
    ole32 = Mock()
    with patch.object(sys, "platform", "win32"), patch.object(
        ctypes, "WinDLL", return_value=ole32, create=True
    ):
        calls, statuses, threads, worker_id = run_input_worker(ole32)

    assert calls == [
        ("initialize",),
        ("open", 4), ("start",), ("listen",), ("close",),
        ("open", 4), ("start",), ("listen",), ("close",),
        ("uninitialize",),
    ]
    assert statuses == [("audio", "ready"), ("audio", "ready")]
    assert set(threads) == {worker_id}
    ole32.CoInitializeEx.assert_called_once_with(None, 0)
    ole32.CoUninitialize.assert_called_once_with()


@pytest.mark.parametrize("hresult", [0, 1, -2147417850, -2147467259])
def test_com_reference_is_released_only_after_success_even_on_body_error(hresult):
    ole32 = Mock()
    ole32.CoInitializeEx.return_value = hresult
    with patch.object(sys, "platform", "win32"), patch.object(
        ctypes, "WinDLL", return_value=ole32, create=True
    ):
        with pytest.raises(RuntimeError, match="audio device unavailable"):
            with audio_devices.audio_input_com_apartment():
                raise RuntimeError("audio device unavailable")

    assert ole32.CoUninitialize.call_count == (1 if hresult in (0, 1) else 0)


def test_com_is_not_loaded_off_windows():
    with patch.object(sys, "platform", "linux"), patch.object(
        ctypes, "WinDLL", create=True
    ) as win_dll:
        with audio_devices.audio_input_com_apartment():
            pass

    win_dll.assert_not_called()
