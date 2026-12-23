"""Check the isolated distribution and report comparable release sizes."""
import base64
import json
from pathlib import Path
import struct
import subprocess
import sys
import tarfile
import zipfile


def deny_sockets():
    # Run in a fresh child before exec. libseccomp resolves syscall numbers
    # for the host architecture.
    import ctypes as c
    import errno
    import socket

    lib = c.CDLL("libseccomp.so.2")
    lib.seccomp_init.restype = c.c_void_p
    ctx = c.c_void_p(lib.seccomp_init(0x7fff0000))  # SCMP_ACT_ALLOW
    if not ctx:
        raise RuntimeError("seccomp_init failed")
    for name in (b"socket", b"socketpair"):
        number = lib.seccomp_syscall_resolve_name(name)
        if number < 0 or lib.seccomp_rule_add(ctx, 0x50000 | errno.EPERM, number, 0):
            raise RuntimeError(f"cannot deny {name!r}")
    if lib.seccomp_load(ctx):
        raise RuntimeError("cannot install seccomp filter")
    lib.seccomp_release(ctx)
    try:
        socket.socket()
    except PermissionError:
        return
    raise RuntimeError("seccomp did not deny socket creation")


def smoke(binary, prefix=()):
    commands = [
        {"op": "load", "html": "<body><script>document.body.style.background='red'</script>",
         "width": 64, "height": 32, "scale": 2},
        {"op": "capture"},
        {"op": "stop"},
    ]
    run = subprocess.run([*prefix, binary], input="".join(json.dumps(c) + "\n" for c in commands),
                         stdout=subprocess.PIPE, text=True, timeout=60, check=True)
    replies = [json.loads(line) for line in run.stdout.splitlines()]
    if len(replies) != len(commands) or not all(r["ok"] is True for r in replies):
        raise RuntimeError("isolated pipe failed")
    png = base64.b64decode(replies[1]["png"], validate=True)
    if not png.startswith(b"\x89PNG\r\n\x1a\n") or struct.unpack(">II", png[16:24]) != (128, 64):
        raise RuntimeError("invalid isolated capture")


def check(name):
    windows = name.endswith("-windows")
    exe = ".exe" if windows else ""
    ext = ".zip" if windows else ".tar.gz"
    archive = Path(name + "-isolated" + ext)
    if windows:
        with zipfile.ZipFile(archive) as package:
            entries = {item.filename for item in package.infolist() if not item.filename.lower().endswith(".dll")}
    else:
        with tarfile.open(archive) as package:
            entries = set(package.getnames())
    if entries != {"obscura-isolated" + exe, "LICENSE", "NOTICE", "THIRD-PARTY-LICENSES"}:
        raise RuntimeError(f"unexpected isolated archive entries: {entries}")
    binary = Path("dist/isolated") / ("obscura-isolated" + exe)
    smoke(binary)
    if sys.platform == "linux":
        smoke(binary, [sys.executable, __file__, "--deny-sockets"])
    elif sys.platform == "darwin":
        smoke(binary, ["sandbox-exec", "-p", "(version 1) (allow default) (deny network*)"])

    print(f"### {name}\n")
    print("| Variant | Main executable (bytes) | Archive (bytes) |")
    print("| --- | ---: | ---: |")
    for variant in ("default", "stealth", "isolated"):
        if not (Path("dist") / variant).is_dir():
            continue
        suffix = "" if variant == "default" else "-" + variant
        binary = "obscura-isolated" if variant == "isolated" else "obscura"
        size = (Path("dist") / variant / (binary + exe)).stat().st_size
        compressed = Path(name + suffix + ext).stat().st_size
        print(f"| {variant} | {size:,} | {compressed:,} |")


if __name__ == "__main__":
    if sys.argv[1] == "--deny-sockets":
        import os
        deny_sockets()
        os.execv(sys.argv[2], sys.argv[2:])
    check(sys.argv[1])
