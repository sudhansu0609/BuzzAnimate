"""Delete target/debug artifacts whose cargo unit hash the current workspace build does not use.

usage: python prune_debug.py <repo> [--dry]
"""
import json, os, re, shutil, subprocess, sys

repo = sys.argv[1]
dry = "--dry" in sys.argv
dbg = os.path.join(repo, "target", "debug")
HASH = re.compile(r"-([0-9a-f]{16})(?:\.|$)")

p = subprocess.run(
    ["cargo", "build", "--workspace", "--lib", "--bins", "--tests", "--keep-going", "-j", "3", "--message-format=json"],
    cwd=repo, capture_output=True, text=True, encoding="utf-8", errors="replace",
)
used = set()
for line in p.stdout.splitlines():
    if not line.startswith("{"):
        continue
    for m in re.finditer(r"-([0-9a-f]{16})(?=[\\/.\"]|$)", line.replace("\\\\", "/")):
        used.add(m.group(1))
if len(used) < 200:
    sys.exit(f"only {len(used)} hashes seen (build output: {p.stderr[-500:]}); refusing to prune")

freed = 0
count = 0
for sub in ("deps", ".fingerprint", "build"):
    d = os.path.join(dbg, sub)
    for name in os.listdir(d):
        m = HASH.search(name)
        if not m or m.group(1) in used:
            continue
        path = os.path.join(d, name)
        size = 0
        if os.path.isdir(path):
            for root, _, files in os.walk(path):
                for f in files:
                    try:
                        size += os.path.getsize(os.path.join(root, f))
                    except OSError:
                        pass
        else:
            size = os.path.getsize(path)
        freed += size
        count += 1
        if not dry:
            if os.path.isdir(path):
                shutil.rmtree(path, ignore_errors=True)
            else:
                try:
                    os.remove(path)
                except OSError:
                    pass
print(f"hashes in use: {len(used)}; {'would delete' if dry else 'deleted'} {count} entries, {freed / 2**30:.1f} GiB")
