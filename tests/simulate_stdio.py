"""Exercise the compiled example hosts with browser-style stdin/stdout frames."""

import io
import json
import queue
import struct
import subprocess
import sys
import threading
from pathlib import Path


def frame_payload(payload):
    return struct.pack("=I", len(payload)) + payload


def frame(message):
    payload = json.dumps(message, ensure_ascii=False, separators=(",", ":")).encode(
        "utf-8"
    )
    return frame_payload(payload)


def read_exact(stream, length):
    chunks = []
    remaining = length
    while remaining:
        chunk = stream.read(remaining)
        if not chunk:
            raise AssertionError(f"expected {remaining} more frame bytes")
        chunks.append(chunk)
        remaining -= len(chunk)
    return b"".join(chunks)


def read_frame(stream):
    header = read_exact(stream, 4)
    length = struct.unpack("=I", header)[0]
    assert length <= 1_048_576, f"oversized host reply: {length} bytes"
    return json.loads(read_exact(stream, length))


def check_one_shot(executable):
    for request, expected in [
        ({"ping": "héllo 🌍"}, {"ok": True, "pong": "héllo 🌍"}),
        ({"unexpected": True}, {"ok": False, "error": "expected_ping"}),
    ]:
        result = subprocess.run(
            [str(executable)], input=frame(request), capture_output=True, timeout=10
        )
        assert result.returncode == 0, result.stderr.decode(errors="replace")
        output = io.BytesIO(result.stdout)
        assert read_frame(output) == expected
        assert output.read() == b"", "unexpected bytes after the first reply"

    result = subprocess.run(
        [str(executable)], input=frame_payload(b"{bad-json"), capture_output=True, timeout=10
    )
    assert result.returncode == 0, result.stderr.decode(errors="replace")
    output = io.BytesIO(result.stdout)
    assert read_frame(output) == {"ok": False, "error": "invalid_json"}
    assert output.read() == b"", "unexpected bytes after an invalid request"


def check_port(executable):
    process = subprocess.Popen(
        [str(executable)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    replies = queue.Queue()

    def reader():
        try:
            for _ in range(2):
                replies.put((True, read_frame(process.stdout)))
        except BaseException as error:
            replies.put((False, error))

    thread = threading.Thread(target=reader, daemon=True)
    thread.start()
    try:
        for ping in ["first", "héllo 🌍"]:
            process.stdin.write(frame({"ping": ping}))
            process.stdin.flush()
            success, reply = replies.get(timeout=10)
            if not success:
                raise reply
            assert reply == {"ok": True, "pong": ping}
        process.stdin.close()
        assert process.wait(timeout=10) == 0, process.stderr.read().decode(
            errors="replace"
        )
        thread.join(timeout=1)
        assert not thread.is_alive(), "reader did not finish"
        assert process.stdout.read() == b"", "unexpected bytes after the second reply"
    finally:
        if process.poll() is None:
            process.kill()
            process.wait(timeout=10)


def main():
    examples = Path(sys.argv[1])
    suffix = ".exe" if sys.platform == "win32" else ""
    check_one_shot(examples / f"one_shot{suffix}")
    check_port(examples / f"async_echo{suffix}")
    print("stdio simulation passed for one_shot and async_echo")


if __name__ == "__main__":
    main()
