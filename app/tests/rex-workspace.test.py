"""Exercise the Qt client with a disposable, explicitly addressed Rex server."""

import base64
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import termios
import time
import tty
from urllib.parse import quote


def read_clipboard():
    # Run *inside* the test pane. The offscreen Qt platform owns the clipboard.
    import select

    before = termios.tcgetattr(0)
    try:
        tty.setraw(0)
        os.write(1, b"\x1b]52;c;?\x07")
        reply = bytearray()
        while select.select([0], [], [], 3)[0]:
            part = os.read(0, 4096)
            if not part:
                break
            reply.extend(part)
            if reply.endswith(b"\x07"):
                break
    finally:
        termios.tcsetattr(0, termios.TCSANOW, before)
    path = Path.home() / "reply"
    path.with_suffix(".tmp").write_bytes(reply)
    path.with_suffix(".tmp").rename(path)


def wait_until(condition):
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        if condition():
            return
        time.sleep(0.05)
    raise AssertionError(f"Timed out at {condition.__code__.co_filename}:{condition.__code__.co_firstlineno}")


def stop(process):
    process.terminate()
    try:
        process.wait(timeout=4)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()


def check(home, app):
    socket = home / "server.sock"
    address = "unix://" + str(socket)
    env = dict(HOME=str(home), PATH=os.environ["PATH"], LANG="C.UTF-8", SHELL="/bin/bash",
               XDG_RUNTIME_DIR=str(home), REX_SERVER=address, QT_QPA_PLATFORM="offscreen",
               QT_QUICK_BACKEND="software", GTK_OVERLAY_SCROLLING="1", DBUS_SESSION_BUS_ADDRESS="disabled:")
    settings = home / ".config/little-arms/settings.ini"
    settings.parent.mkdir(parents=True)
    rex = shutil.which("rex")
    if not rex:
        raise SystemExit("Put the Rex CLI on PATH to run this test.")

    def command(*args, success=True):
        result = subprocess.run([rex, "--autostart=false", "--timeout=4s", *args],
                                cwd=home, env=env, text=True, capture_output=True, timeout=8)
        assert (result.returncode == 0) == success, (args, result.stdout, result.stderr)
        return result.stdout.strip()

    def act(name, success=True, **values):
        return command("-C", "test-" + mode, "do", name, "--args", json.dumps(values), "--json", success=success)

    def tabs(session):
        data = json.loads(command("window", "ls", "-s", session, "--json"))
        return [(w["window_id"], w["focused_block_id"]) for w in data.get("windows", [])]

    def connected():
        clients = json.loads(command("client", "ls", "--json"))["clients"]
        return any(c["info"]["kind"] == "app" and c["connection_state"] == "connected" for c in clients)

    server = subprocess.Popen([rex, "server", "run", "--restore=false", "--listen=" + address,
                               "--state-dir=" + str(home / "state")], env=env, cwd=home, stderr=subprocess.DEVNULL)
    try:
        wait_until(socket.is_socket)
        status = json.loads(command("server", "status", "--json"))
        print("Testing against Rex", status["rex_version"])
        one = command("new", "one")
        two = command("new", "two")
        first, second = tabs(one), tabs(two)
        link = "rex://session/" + quote(one) + "?host=" + status["host_id"]
        for mode in ("deny", "allow"):
            # The link has to win over a conflicting remembered session.
            settings.write_text(f"[General]\nclientLabel=test-{mode}\nlastSessionId={two}\n"
                                f"remoteControl=true\nclipboardReadAccess={mode}\n")
            client = subprocess.Popen([app, link], env=env, cwd=home)
            try:
                wait_until(connected)
                # A signed scroll to the visible pane doubles as a readiness check.
                def ready():
                    try:
                        act("client.scroll.pages", count=-0.5, session_id=one, block_id=first[0][1])
                        return True
                    except AssertionError as e:
                        if "not visible" not in str(e) and "not found" not in str(e):
                            raise
                        return False

                wait_until(ready)
                act("client.scroll.lines", count=0.5, success=False)
                act("client.list.next", success=False)
                act("client.session.copy_link")
                reply = home / "reply"
                reply.unlink(missing_ok=True)
                command("send", "-s", one, "python3 read.py --inside\r")
                wait_until(reply.exists)
                expected = base64.b64encode(link.encode()) if mode == "allow" else b""
                assert reply.read_bytes() == b"\x1b]52;c;" + expected + b"\x07"
                act("client.setting.interface.tab_closing.last_tab", value="keep_session")
                act("client.tab.move_to_next_session")
                wait_until(lambda: not tabs(one) and sorted(tabs(two)) == sorted(first + second))
                act("client.tab.move_to_previous_session", window_id=first[0][0])
                wait_until(lambda: tabs(one) == first and tabs(two) == second)
                act("client.tab.close")
                wait_until(lambda: not tabs(one))
                act("client.undo_close")
                wait_until(lambda: tabs(one) == first)
                if mode == "allow":
                    # A program exiting has a different event path from the Close Tab action.
                    wait_until(ready)
                    command("send", "-s", one, "exit\r")
                    wait_until(lambda: not tabs(one))
                    act("client.tab.new", session_id=one)
                    wait_until(lambda: tabs(one))
                    act("client.setting.interface.tab_closing.last_tab", value="close_session")
                    command("send", "-s", one, "exit\r")
                    wait_until(lambda: all(s["session_id"] != one for s in json.loads(command("ls", "--json"))["sessions"]))
                    assert tabs(two) == second
            finally:
                stop(client)
        print("Session links, clipboard permission, transfer, undo and both shell-exit policies passed.")
    finally:
        stop(server)


if __name__ == "__main__":
    if sys.argv[1:] == ["--inside"]:
        read_clipboard()
    else:
        binary = Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/little-arms").resolve()
        with tempfile.TemporaryDirectory(prefix="la-", dir="/tmp") as tmp:
            shutil.copyfile(__file__, Path(tmp) / "read.py")
            check(Path(tmp), binary)
