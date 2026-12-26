"""Run the Linux live suites after building accordance-server in the debug profile."""

import os
from pathlib import Path
import re
import secrets
import socket
import subprocess
import tempfile
import time


def wait_for_server(server, port):
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        if server.poll() is not None:
            raise RuntimeError(f"Server exited during startup ({server.returncode})")
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=1):
                return
        except OSError:
            time.sleep(0.1)
    raise TimeoutError("Local server did not start")


def test_accounts(env, port):
    env = dict(env, ACCORDANCE_TEST_URL=f"http://127.0.0.1:{port}")
    for account in (1, 2):
        env[f"ACCORDANCE_TEST_IDENTITY_{account}"] = "test" + secrets.token_hex(4)
        env[f"ACCORDANCE_TEST_PASSWORD_{account}"] = secrets.token_urlsafe(18)
    return env


def run_test(command, env, name):
    result = subprocess.run(
        [*command, "--exact", name], env=env, stdout=subprocess.PIPE, text=True
    )
    # Keep session data out of failure logs and catch stale test filters.
    for line in result.stdout.splitlines():
        if re.fullmatch(r"test [\w:]+ \.\.\. (ok|FAILED)", line):
            print(line, flush=True)
        elif re.search(r"panicked at crates/[\w./-]+\.rs:\d+:\d+:$", line):
            print(line, flush=True)
    result.check_returncode()
    if "test result: ok. 1 passed;" not in result.stdout:
        raise RuntimeError(f"Expected one live test for {name}")


def with_server(command, env, name):
    # Join limits and active sessions must not carry over between scenarios.
    binary = Path(env.get("CARGO_TARGET_DIR", "target")) / "debug/accordance-server"
    with tempfile.TemporaryDirectory() as root:
        with socket.socket() as http, socket.socket() as media:
            http.bind(("127.0.0.1", 0))
            media.bind(("127.0.0.1", 0))
            port = http.getsockname()[1]
            media_port = media.getsockname()[1]

        # An empty announced address keeps media on loopback too. Server logs
        # can include the initial owner claim, so keep them out of CI output.
        server = subprocess.Popen(
            [binary],
            env=dict(
                env,
                ACCORDANCE_HOST="127.0.0.1",
                ACCORDANCE_PORT=str(port),
                ACCORDANCE_WEBRTC_PORT=str(media_port),
                ACCORDANCE_WEBRTC_ANNOUNCED_ADDRESS="",
                ACCORDANCE_DATA_PATH=f"{root}/data",
                ACCORDANCE_STORAGE_PATH=f"{root}/storage",
            ),
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        try:
            wait_for_server(server, port)
            run_test(command, test_accounts(env, port), name)
            if server.poll() is not None:
                raise RuntimeError(f"Server exited during {name}")
        finally:
            server.terminate()
            try:
                server.wait(timeout=15)
            except subprocess.TimeoutExpired:
                server.kill()
                server.wait()
                raise


def run_suite(package, *targets, name=None):
    env = {k: v for k, v in os.environ.items() if not k.startswith("ACCORDANCE_")}
    command = ["cargo", "test", "--locked", "-p", package, *targets, "--", "--ignored", "--color=never"]
    if name:
        with_server(command, env, name)
        return
    listing = subprocess.check_output([*command, "--list"], env=env, text=True)
    tests = [line.removesuffix(": test") for line in listing.splitlines() if line.endswith(": test")]
    if not tests:
        raise RuntimeError(f"No live tests found for {package}")
    for test in tests:
        with_server(command, env, test)


if __name__ == "__main__":
    run_suite("accordance-api", "--test", "live")
    run_suite("voice-engine", "--test", "live")
    run_suite(
        "app", "--no-default-features", "--features", "native,vaapi", "--bin", "accordance",
        name="push_to_talk::live::hold_release_and_focus_loss",
    )
