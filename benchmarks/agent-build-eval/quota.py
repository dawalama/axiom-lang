"""Persist provider cooldowns across restarts without saving provider errors."""

from email.utils import parsedate_to_datetime
from pathlib import Path
import math
import os
import threading
import time

DEFAULT_WAIT = 5 * 3600
_lock = threading.Lock()


class Limited(RuntimeError):
    def __init__(self, retry_after=None):
        super().__init__("Provider rate limit")
        self.retry_after = retry_after


def delay(value):
    try:
        seconds = float(value)
    except (TypeError, ValueError):
        try:
            seconds = parsedate_to_datetime(value).timestamp() - time.time()
        except (TypeError, ValueError, OverflowError, AttributeError):
            return DEFAULT_WAIT
    return (
        max(1, math.ceil(seconds))
        if math.isfinite(seconds) and seconds >= 0
        else DEFAULT_WAIT
    )


def marker(root, model):
    provider = model.split(":", 1)[0] if ":" in model else "codex"
    return Path(root) / f"{provider}.resume"


def remaining(path):
    try:
        return max(0, math.ceil(float(path.read_text()) - time.time()))
    except FileNotFoundError:
        return 0


def pause(path, error):
    with _lock:
        seconds = max(remaining(path), delay(error.retry_after))
        tmp = path.with_suffix(f".{os.getpid()}.tmp")
        tmp.write_text(str(time.time() + seconds))
        tmp.replace(path)
        print(f"{path.stem} quota reached. Retrying in {seconds}s.", flush=True)
