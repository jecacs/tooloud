#!/usr/bin/env python3
"""Exercise the Linux worker through the real session protocol with owned PIDs."""

import argparse
import base64
import ctypes
import json
import os
from pathlib import Path
import select
import signal
import subprocess
import sys
import time


ROOT = Path(__file__).resolve().parents[4]
FIXTURES = ROOT / "tests/fixtures/import"
GP = FIXTURES / "s1-guitar-synthetic.gp"
XML = FIXTURES / "guitar.musicxml"
ADAPTER = ROOT / "apps/desktop/import/read-gp.mjs"
PAGE = {
    "first": 1,
    "count": 8,
    "step": {"base": "quarter", "dots": 0, "tuplet": None},
    "staff": None,
    "voice": 1,
    "caret": None,
}


def until(check, deadline, description):
    while time.monotonic() < deadline:
        result = check()
        if result:
            return result
        time.sleep(0.002)
    raise AssertionError(f"Timed out waiting for {description}")


def read_proc(path):
    try:
        return path.read_bytes()
    except (FileNotFoundError, ProcessLookupError):
        return b""


def children(pid):
    tasks = Path(f"/proc/{pid}/task")
    return {
        int(child)
        for task in tasks.glob("*/children")
        for child in read_proc(task).split()
    }


def argv(pid):
    return read_proc(Path(f"/proc/{pid}/cmdline")).rstrip(b"\0").split(b"\0")


def stopped(pid):
    return b"\nState:\tT " in read_proc(Path(f"/proc/{pid}/status"))


def send(fd, sig):
    try:
        signal.pidfd_send_signal(fd, sig)
    except ProcessLookupError:
        pass


def reap_completed():
    while True:
        try:
            if os.waitpid(-1, os.WNOHANG)[0] == 0:
                return
        except ChildProcessError:
            return


def clean_adopted():
    # This test process is the only subreaper we configure. Its children are
    # the test's own subprocesses and their reparented descendants.
    def drain():
        reap_completed()
        remaining = children(os.getpid())
        for pid in remaining:
            try:
                fd = os.pidfd_open(pid)
            except ProcessLookupError:
                continue
            try:
                if pid in children(os.getpid()):
                    send(fd, signal.SIGKILL)
            finally:
                os.close(fd)
        return not remaining

    until(drain, time.monotonic() + 3, "owned descendants to be reaped")


class Child:
    def __init__(self, *command):
        self.process = subprocess.Popen(
            command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            bufsize=0, process_group=0,
        )
        self.pid = self.process.pid
        self.fds = {self.pid: os.pidfd_open(self.pid)}
        self.input = self.process.stdin.fileno()
        self.output = self.process.stdout.fileno()
        os.set_blocking(self.input, False)
        os.set_blocking(self.output, False)
        self.pending = bytearray()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        try:
            send(self.fds[self.pid], signal.SIGCONT)
            self.process.stdin.close()
            try:
                self.process.wait(timeout=0.5)
            except subprocess.TimeoutExpired:
                send(self.fds[self.pid], signal.SIGKILL)
                self.process.wait(timeout=2)
        finally:
            try:
                clean_adopted()
            finally:
                self.process.stdout.close()
                for fd in self.fds.values():
                    os.close(fd)

    def own(self, pid):
        if pid not in self.fds:
            self.fds[pid] = os.pidfd_open(pid)
        return self.fds[pid]

    def readline(self, deadline):
        while True:
            newline = self.pending.find(b"\n")
            if newline != -1:
                line = bytes(self.pending[:newline])
                del self.pending[:newline + 1]
                return line
            remaining = max(0, deadline - time.monotonic())
            assert select.select([self.output], [], [], remaining)[0], "No reply from child"
            data = os.read(self.output, 65536)
            assert data, "Child closed its reply pipe"
            self.pending.extend(data)
            assert len(self.pending) <= 8 * 1024 * 1024, "Child reply exceeded test budget"

    def call(self, method, **fields):
        prefix = b"import " if method.startswith("import") else b""
        command = json.dumps({"call": method, **fields}).encode()
        data = memoryview(prefix + command + b"\n")
        deadline = time.monotonic() + 3
        while data:
            remaining = max(0, deadline - time.monotonic())
            assert select.select([], [self.input], [], remaining)[1], "Child did not read its request"
            data = data[os.write(self.input, data):]
        return json.loads(self.readline(deadline))

    def request(self, method, **fields):
        reply = self.call(method, **fields)
        assert "ok" in reply, reply
        return reply["ok"]


def edited_score(host):
    page = host.request("open", score="guitar", page=PAGE)
    for number, (onset, fret) in enumerate((("0", 0), ("1", 2)), 1):
        edit = {
            "do": "insertFret",
            "at": {
                "staff": page["staff"], "voice": 1,
                "measure": page["score"]["measures"][0]["measure"], "onset": onset,
            },
            "value": PAGE["step"], "stop": {"string": 1, "fret": fret},
        }
        page = submit(host, page, number, {"do": "edit", "edits": [edit]})
    page = submit(host, page, 3, {"do": "undo"})
    assert page["canUndo"] and page["canRedo"], page
    return page


def submit(host, page, operation, action):
    result = host.request(
        "submit", page=PAGE,
        intent={
            "session": page["score"]["session"], "expected": page["score"]["revision"],
            "operation": f"{operation:032x}", "action": action,
        },
    )
    assert result["reply"]["result"] == "done", result["reply"]
    return result["page"]


def upload(host, page, generation, fixture):
    data = fixture.read_bytes()
    score = page["score"]
    token = host.request(
        "importStart", session=score["session"], revision=score["revision"],
        generation=str(generation), name=fixture.name, size=len(data),
    )["token"]
    for offset in range(0, len(data), 65536):
        chunk = base64.b64encode(data[offset:offset + 65536]).decode()
        host.request("importChunk", token=token, offset=offset, data=chunk)
    started = time.monotonic()
    host.request("importFinish", token=token)
    return token, started


def hold_gp(host, binary, token):
    guardian_args = [os.fsencode(binary), b"--supervise", str(host.pid).encode(), os.fsencode(GP.name)]

    def is_helper(pid):
        return any(
            Path(os.fsdecode(arg)).resolve() == ADAPTER
            for arg in argv(pid) if arg.endswith(b"/read-gp.mjs")
        )

    def find():
        matches = [
            (guardian, parser, node)
            for guardian in children(host.pid) if argv(guardian) == guardian_args
            for parser in children(guardian)
            for node in children(parser) if is_helper(node)
        ]
        assert len(matches) <= 1, matches
        return matches[0] if matches else None

    guardian, parser, node = until(find, time.monotonic() + 3, "the GP helper")
    pids = (guardian, parser, node)
    assert os.getsid(host.pid) == os.getsid(guardian) == os.getsid(os.getpid())
    assert os.getpgid(host.pid) == host.pid
    assert all(os.getpgid(pid) == guardian for pid in pids)
    for pid in pids:
        host.own(pid)
    assert guardian in children(host.pid) and argv(guardian) == guardian_args
    assert parser in children(guardian) and node in children(parser) and is_helper(node)
    send(host.fds[node], signal.SIGSTOP)
    until(lambda: stopped(node), time.monotonic() + 1, "the held GP helper")
    assert host.request("importStatus", token=token)["state"] == "parsing"
    return pids


def gone(pids):
    return all(not Path(f"/proc/{pid}").exists() for pid in pids)


def unchanged(host, page):
    caret = page["stops"][page["caret"]]
    request = {
        **PAGE, "staff": page["staff"],
        "caret": {key: caret[key] for key in ("measure", "onset")},
    }
    assert host.request("read", session=page["score"]["session"], page=request) == page


def review(host, token):
    def status():
        result = host.request("importStatus", token=token)
        return result if result["state"] != "parsing" else None

    result = until(status, time.monotonic() + 3, "the review")
    assert result["state"] == "review" and result["report"]["editable"], result


def recover(host, page):
    unchanged(host, page)
    token, _ = upload(host, page, 2, XML)
    review(host, token)
    unchanged(host, page)
    installed = host.request("importAccept", token=token, operation="f" * 32)["page"]
    assert installed["score"]["session"] != page["score"]["session"]
    assert not installed["canUndo"] and not installed["canRedo"]


def timeout(host, page, token, started):
    reads = 0

    def failed():
        nonlocal reads
        status = host.request("importStatus", token=token)
        if status["state"] == "failed":
            assert "time limit" in status["message"], status
            return True
        assert status["state"] == "parsing", status
        unchanged(host, page)
        reads += 1
        time.sleep(0.05)
        return False

    until(failed, started + 12, "the ten-second parser timeout")
    elapsed = time.monotonic() - started
    assert 9.8 <= elapsed < 12, elapsed
    return reads


def exercise(profile, mode):
    target = ROOT / "apps/desktop/session/target" / profile
    with Child(target / "session-stdio") as host:
        page = edited_score(host)
        token, started = upload(host, page, 1, GP)
        guardian, parser, node = pids = hold_gp(host, target / "import-worker", token)
        checked = time.monotonic()
        reads = 0
        if mode == "interrupt":
            send(host.fds[host.pid], signal.SIGINT)
            assert host.process.wait(timeout=2) == -signal.SIGINT
        elif mode == "eof":
            host.process.stdin.close()
            assert host.process.wait(timeout=2) == 0
        elif mode == "cancel":
            host.request("importCancel", token=token)
            assert host.call("importStatus", token=token)["error"]["reason"] == "staleImport"
            unchanged(host, page)
        elif mode == "success":
            send(host.fds[node], signal.SIGCONT)
            review(host, token)
            unchanged(host, page)
        elif mode == "timeout":
            reads = timeout(host, page, token, started)
            assert reads > 5, reads
        elif mode == "backstop":
            send(host.fds[host.pid], signal.SIGSTOP)
            until(lambda: stopped(host.pid), checked + 1, "the suspended session")
            until(lambda: gone((parser, node)) and select.select([host.fds[guardian]], [], [], 0)[0],
                  started + 12, "the independent guardian backstop")
            send(host.fds[host.pid], signal.SIGCONT)
            timeout(host, page, token, started)
        else:
            raise AssertionError(mode)

        def retired():
            if mode in {"interrupt", "eof"}:
                reap_completed()
            return gone(pids)

        deadline = checked + 2 if mode in {"interrupt", "eof", "cancel", "success"} else started + 12
        until(retired, deadline, "guardian, parser and helper to disappear")
        elapsed = time.monotonic() - (checked if mode in {"interrupt", "eof", "cancel", "success"} else started)
        if mode in {"timeout", "backstop", "cancel"}:
            recover(host, page)
        if mode == "interrupt":
            assert not host.process.stdin.closed and time.monotonic() < started + 10
        print(f"{profile} {mode}: {elapsed:.3f}s, {reads} unchanged reads, all owned worker PIDs reaped", flush=True)


def start_stopped(worker):
    # Stop in a shell before exec so owner loss is deterministic during setup.
    launch = subprocess.Popen(
        ["/usr/bin/sh", "-c", 'kill -STOP $$; exec "$@"', "held-guardian",
         worker, "--supervise", str(os.getpid()), GP.name],
        stdout=subprocess.DEVNULL, process_group=0,
    )
    print(launch.pid, flush=True)
    signal.pause()


def loss_before_spawn(profile):
    worker = ROOT / "apps/desktop/session/target" / profile / "import-worker"
    with Child(sys.executable, __file__, "--start-stopped", worker) as owner:
        launcher = int(owner.readline(time.monotonic() + 3))
        assert launcher in children(owner.pid)
        handle = owner.own(launcher)
        until(lambda: stopped(launcher), time.monotonic() + 1, "the pre-exec guardian")
        send(owner.fds[owner.pid], signal.SIGKILL)
        assert owner.process.wait(timeout=2) == -signal.SIGKILL
        assert launcher in children(os.getpid()), "Test did not adopt the stopped guardian"
        send(handle, signal.SIGCONT)
        def guardian_exit():
            found, status = os.waitpid(launcher, os.WNOHANG)
            return (status,) if found else None

        (status,) = until(guardian_exit, time.monotonic() + 2, "guardian startup refusal")
        assert os.waitstatus_to_exitcode(status) == 1, status
        assert not children(os.getpid()) and not owner.process.stdin.closed
        print(f"{profile} pre-spawn loss: guardian refused its dead owner, no parser remains", flush=True)


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "--start-stopped":
        start_stopped(sys.argv[2])
        return
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("profile", choices=("debug", "release"))
    args = cli.parse_args()
    os.close(os.pidfd_open(os.getpid()))
    # PR_SET_CHILD_SUBREAPER. No library or desktop process is made a subreaper.
    libc = ctypes.CDLL(None, use_errno=True)
    if libc.prctl(36, 1, 0, 0, 0) != 0:
        raise OSError(ctypes.get_errno(), "could not isolate test subprocess ownership")
    try:
        loss_before_spawn(args.profile)
        for mode in ("success", "eof", "cancel", "timeout", "interrupt", "backstop"):
            exercise(args.profile, mode)
    finally:
        clean_adopted()


if __name__ == "__main__":
    main()
