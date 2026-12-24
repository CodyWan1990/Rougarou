"""Index the reference tree and detect additions missing from the port checklist."""
import hashlib
import json
import re
from pathlib import Path
from collections import defaultdict

from names import plain, renamed

project = Path(__file__).resolve().parents[1]
source = project.parent / "paw2-shell"
coverage = (project / "docs/PORT.md").read_text()
groups = defaultdict(list)
for area in ("src", "tests", "protocols", "packaging", "docs", "assets", "tools"):
    for path in sorted((source / area).rglob("*")):
        if path.is_file():
            rel = path.relative_to(source)
            group = "/".join(rel.parts[:3 if rel.parts[:2] == ("src", "shell") else 2]) if len(rel.parts)>2 else area
            groups[group].append((str(rel), path.read_bytes()))
print("| Reference area | Files | Source lines | Content fingerprint |")
print("| --- | ---: | ---: | --- |")
for group, files in sorted(groups.items()):
    digest = hashlib.sha256()
    lines = 0
    for name, data in files:
        digest.update(name.encode() + b"\0" + data)
        if b"\0" not in data:
            lines += len(data.splitlines())
    print(f"| {group} | {len(files)} | {lines} | `{digest.hexdigest()[:12]}` |")
factory = (source / "src/shell/bar/widget_factory.cpp").read_text().split("kBuiltinWidgets =", 1)[1]
widgets = re.findall(r'^      \{"([\w-]+)", \[', factory, re.M)
print("\nRegistered widgets\n\n" + ", ".join(f"`{w}`" for w in widgets))
for case in sorted((source / "tests").glob("*_test.cpp")):
    if case.name not in coverage:
        raise SystemExit(f"Missing regression case: {case.name}")
def lacks(ours, theirs):
    """Whether something of `theirs` is missing or different; texts of our own may be added."""
    if isinstance(theirs, dict):
        return not isinstance(ours, dict) or any(key not in ours or lacks(ours[key], value) for key, value in theirs.items())
    return ours != theirs


for path in (source / "assets").rglob("*"):
    if path.is_file():
        name = str(path.relative_to(source / "assets"))
        copy = project / "assets/shell" / plain(name)
        # The settings entry, icon and default wallpaper are this desktop's own.
        if name.endswith(".desktop") or name in ("paw2.svg", "paw2-default-bg.png"):
            continue
        # Pywalfox's, under the MPL, and not used here.
        if name.startswith("firefox_theme/"):
            continue
        if name == "translations/en.json":
            if lacks(json.loads(copy.read_bytes()), json.loads(renamed(name, path.read_bytes()).replace(b"rougarou.svg", b"rougarou.png"))):
                raise SystemExit(f"Text missing or different: {path.name}")
            continue
        if not copy.is_file() or copy.read_bytes() != renamed(name, path.read_bytes()).replace(b"rougarou.svg", b"rougarou.png"):
            raise SystemExit(f"Asset differs: {path.name}")
schema = (source / "src/cli/schema_msg.h").read_text()
commands = {plain(name) for name in re.findall(r'Command\s+\w+\{\s*"([\w-]+)"', schema)}
commands.discard("msg")
rows = re.findall(r"^\| `([\w-]+)` \| (Preview|Pending) \|", coverage, re.M)
listed = {name for name, _ in rows}
if commands != listed or len(rows) != len(listed):
    raise SystemExit(f"Check command inventory for duplicates or changes: {commands ^ listed}")
completion = (project / "src/shell/completions.rs").read_text()
messages = set(completion.split('MESSAGES: &str = "', 1)[1].split('"', 1)[0].split())
preview = {name for name, status in rows if status == "Preview"} | {"launch-app", "launch-default"}
if messages != preview:
    raise SystemExit(f"Completions differ from preview list: {messages ^ preview}")
