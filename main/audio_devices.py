"""Audio device discovery and stable selection for PortAudio backends."""

import ctypes
import logging
import sys
from contextlib import contextmanager
from typing import Any, Optional


_LOG = logging.getLogger(__name__)
_COINIT_MULTITHREADED = 0
_RPC_E_CHANGED_MODE = 0x80010106


@contextmanager
def audio_input_com_apartment():
    """Initialize COM on the Windows input worker before any WASAPI calls."""
    if sys.platform != "win32":
        yield
        return

    ole32 = ctypes.WinDLL("ole32")
    initialize = ole32.CoInitializeEx
    initialize.argtypes = (ctypes.c_void_p, ctypes.c_ulong)
    initialize.restype = ctypes.c_long
    uninitialize = ole32.CoUninitialize
    uninitialize.argtypes = ()
    uninitialize.restype = None

    result = initialize(None, _COINIT_MULTITHREADED)
    # S_OK and S_FALSE both own one COM reference. RPC_E_CHANGED_MODE means
    # another apartment is already active; do not uninitialize someone else's.
    owns_reference = result >= 0
    if not owns_reference and result & 0xFFFFFFFF != _RPC_E_CHANGED_MODE:
        # Keep legacy input backends usable even if COM itself fails.
        _LOG.warning("Audio input COM initialization failed (0x%08X)", result & 0xFFFFFFFF)
    try:
        yield
    finally:
        if owns_reference:
            uninitialize()


class AudioDeviceError(RuntimeError):
    pass


def _get_sounddevice(sd_module=None):
    if sd_module is not None:
        return sd_module
    import sounddevice as sd

    return sd


def normalize_device_selector(value: Any) -> Optional[dict]:
    if not isinstance(value, dict):
        return None
    name = str(value.get("name") or "").strip()
    host_api = str(value.get("host_api") or "").strip()
    if not name or not host_api:
        return None
    return {"name": name, "host_api": host_api}


def list_audio_devices(sd_module=None) -> dict:
    """Return serializable input/output device lists with runtime-only indices."""
    sd = _get_sounddevice(sd_module)
    devices = list(sd.query_devices())
    host_apis = list(sd.query_hostapis())
    defaults = list(sd.default.device)
    default_input = defaults[0] if len(defaults) > 0 else -1
    default_output = defaults[1] if len(defaults) > 1 else -1

    inputs = []
    outputs = []
    for index, info in enumerate(devices):
        host_api_index = int(info.get("hostapi", -1))
        host_api = (
            str(host_apis[host_api_index].get("name") or "")
            if 0 <= host_api_index < len(host_apis)
            else "Unknown"
        )
        common = {
            "index": index,
            "name": str(info.get("name") or f"Device {index}"),
            "host_api": host_api,
            "default_samplerate": int(round(float(info.get("default_samplerate") or 0))),
        }
        input_channels = int(info.get("max_input_channels") or 0)
        if input_channels > 0:
            inputs.append({
                **common,
                "direction": "input",
                "channels": input_channels,
                "is_default": index == default_input,
            })
        output_channels = int(info.get("max_output_channels") or 0)
        if output_channels > 0:
            outputs.append({
                **common,
                "direction": "output",
                "channels": output_channels,
                "is_default": index == default_output,
            })

    def sort_key(device: dict):
        host_priority = {
            "windows wasapi": 0,
            "mme": 1,
            "windows directsound": 2,
            "windows wdm-ks": 3,
        }
        return (
            not device["is_default"],
            host_priority.get(device["host_api"].casefold(), 9),
            device["name"].casefold(),
        )

    inputs.sort(key=sort_key)
    outputs.sort(key=sort_key)
    return {"inputs": inputs, "outputs": outputs}


def preferred_audio_devices(device_lists: dict) -> dict:
    """Keep all input backends selectable while deduplicating Windows outputs."""
    inputs = list(device_lists.get("inputs") or [])
    outputs = list(device_lists.get("outputs") or [])
    # A legacy input can work even when its WASAPI counterpart fails to start.
    # The settings picker shows each input's host API so the user can choose.
    for host_api in ("windows wasapi", "mme", "windows directsound", "windows wdm-ks"):
        preferred_outputs = [
            device for device in outputs
            if device["host_api"].casefold() == host_api
        ]
        if preferred_outputs:
            return {"inputs": inputs, "outputs": preferred_outputs}
    return {"inputs": inputs, "outputs": outputs}


def resolve_audio_device(
    kind: str,
    selector: Any = None,
    sd_module=None,
    available_devices: Optional[dict] = None,
) -> dict:
    """Resolve a saved name/host API selector, falling back safely to a default."""
    if kind not in {"input", "output"}:
        raise ValueError(f"Unsupported audio device kind: {kind}")

    device_lists = available_devices if available_devices is not None else list_audio_devices(sd_module)
    collection = device_lists[f"{kind}s"]
    if not collection:
        raise AudioDeviceError(
            "Не найдено ни одного устройства ввода"
            if kind == "input"
            else "Не найдено ни одного устройства воспроизведения"
        )

    normalized = normalize_device_selector(selector)
    if normalized:
        for device in collection:
            if (
                device["name"].casefold() == normalized["name"].casefold()
                and device["host_api"].casefold() == normalized["host_api"].casefold()
            ):
                return {**device, "fallback_reason": None}

    chosen = next((device for device in collection if device["is_default"]), collection[0])
    fallback_reason = None
    if normalized:
        fallback_reason = (
            f"Выбранное устройство недоступно: {normalized['name']} "
            f"({normalized['host_api']}); используется {chosen['name']} ({chosen['host_api']})"
        )
    elif not chosen["is_default"]:
        fallback_reason = (
            f"Системное устройство {kind} не задано; используется "
            f"{chosen['name']} ({chosen['host_api']})"
        )
    return {**chosen, "fallback_reason": fallback_reason}


def choose_input_samplerate(device: dict, preferred: int = 16000, sd_module=None) -> int:
    sd = _get_sounddevice(sd_module)
    rates = [int(preferred), int(device.get("default_samplerate") or 0)]
    last_error = None
    for rate in dict.fromkeys(rate for rate in rates if rate > 0):
        try:
            sd.check_input_settings(
                device=device["index"],
                channels=1,
                dtype="int16",
                samplerate=rate,
            )
            return rate
        except Exception as error:
            last_error = error
    raise AudioDeviceError(
        f"Микрофон {device['name']} не поддерживает подходящий формат: {last_error}"
    )


def choose_output_parameters(device: dict, source_rate: int, sd_module=None) -> dict:
    """Choose a supported output rate and shared WASAPI conversion settings."""
    sd = _get_sounddevice(sd_module)
    extra_settings = None
    if device["host_api"].casefold() == "windows wasapi":
        extra_settings = sd.WasapiSettings(exclusive=False, auto_convert=True)

    rates = [int(source_rate), int(device.get("default_samplerate") or 0)]
    last_error = None
    for rate in dict.fromkeys(rate for rate in rates if rate > 0):
        try:
            sd.check_output_settings(
                device=device["index"],
                channels=1,
                dtype="float32",
                samplerate=rate,
                extra_settings=extra_settings,
            )
            return {"samplerate": rate, "extra_settings": extra_settings}
        except Exception as error:
            last_error = error
    raise AudioDeviceError(
        f"Устройство {device['name']} не поддерживает воспроизведение: {last_error}"
    )
